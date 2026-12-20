# Changelog

<!-- markdownlint-disable MD024 -->

This is a rolling changelog. It describes the latest meaningful project state.
When a new meaningful update replaces this one, the older entry can be
overwritten. Git commits, pull requests and tags keep the historical record; a
date is not used as a cumulative release history.

## Current state (2026-12-20)

NOVA OS is an experimental, pre-1.0 x86-64 operating system. It is **not** a
usable general-purpose OS. Physical-hardware verification is outstanding.

### Real A/B boot-entry and kernel switching with rollback (2026-12-20)

- Installed systems now get real Limine A/B boot entries and two separate kernel files on the ESP. The installer validates the source Limine configuration and kernel, generates `/boot/limine/limine.conf` with `/NOVA OS` → `boot():/boot/limine/nova-kernel` (slot A) and `/NOVA OS Slot B` → `boot():/boot/limine/nova-kernel-b` (slot B), sets `timeout: 0` and `default_entry: 1`, and copies the kernel to both paths. The production ISO keeps its single-entry configuration unchanged. Installed payload count is 40 files (was 39).
- New host-tested `crates/updates/src/bootentry.rs` renders the A/B configuration, validates the complete two-entry layout (both entry labels, kernel paths, `timeout: 0`, required `protocol`, `paging_mode`, `kaslr` and `randomise_hhdm_base` settings, bounded 1024-byte ASCII input) and rewrites only the single `default_entry` digit. `services/update/src/runtime_storage.rs` adds shared `ensure_boot_entry`, which reads the file, validates it, rewrites it when the default differs, flushes and reads it back; the update service fails closed on a missing, invalid or unwritable configuration during activation (cleaning staged files and leaving metadata untouched), switches the entry to the candidate slot before recording the pending update, keeps it on a healthy boot, restores the previous entry on rollback, and keeps recovery operations aligned with the repaired or restored slot.
- The kernel adds a Limine executable-file request (`crates/boot-protocol`) and `kernel/src/bootslot.rs`: it reads the loaded kernel path, logs `[BOOT] Kernel image: <path>` and `[BOOT] Boot slot: A|B`, and prefers `/slots/a` or `/slots/b` when loading a disk-backed `.nexe` before the base `/system` path.
- Validation: the clean candidate ISO `f78e70ae060546ca9ddfb80baca091eaa5581e06955d119d69afa8d6f66d98f8` (21,544,960 bytes) built from commit `8663b9de091dcc6a604076da7137a055928c11d2` (`source_dirty: false`) passed the seven-test QEMU/OVMF boot suite and the `update`, `recovery`, `boot-switch` and `install` runtime acceptance scenarios on the same ISO. The new disk-only `boot-switch` scenario boots a GPT/EFI-system FAT32 ESP under OVMF and confirms stage switches `default_entry` to slot B, the next boot loads `/boot/limine/nova-kernel-b` with `[BOOT] Boot slot: B`, a healthy candidate stays on slot B across an idle reboot, and with a failed candidate the rollback boot restores `default_entry: 1` so the next boot loads `/boot/limine/nova-kernel` with `[BOOT] Boot slot: A`; user data is preserved and the exact configuration bytes are checked on disk after every boot. The `update` and `recovery` scenarios now assert the B and A configurations and the `[UPDATE] boot-entry default=...` / `[RECOVERY] boot-entry default=A` markers; `update` also confirms that an invalid `default_entry: 7` configuration fails closed during staging (error result, no activation, staged file removed, markers and configuration unchanged). The `install` scenario checked the generated configuration and slot B kernel on the installed disk and the slot A kernel path on both installed-disk boots; its write and verification now take about 45 minutes under software emulation because both kernel copies (about 14.4 MiB each) are written through emulated ATA PIO, so its wait limit was raised from 30 to 75 minutes. The other runtime scenarios (`logging`, `ui`, `usb`, `window`, `audio`, `network`, `disk-nexe`) were not re-run for this change set and were last verified on candidate `b2afb121638e6de3ad7c8bc3a7392f2db0600bd4a1f26efee9939ce6f523ef1c`.
- Local checks passed on the source tree: formatting, 2,012 workspace tests, 11 devtools tests, 173 Python tooling tests (1 skipped), host and freestanding Clippy plus the four kernel-feature Clippy variants, `nova verify`, `nova links`, badge check and Markdown lint (121 files).
- CI run `50689112789` for `8663b9d` passed all six jobs: consolidated QEMU boot validation on Windows and Linux, host checks on Ubuntu, macOS and Windows, and the blocking FreeBSD tooling check. The final documentation commit is checked by the same workflow.
- Limitation: Limine 12.11.3 has no boot-attempt counter or fallback entry, so a candidate kernel that fails before the update service runs still needs the boot menu or recovery to select the previous slot; service-level failure detection and health rollback work automatically. Both installed kernel files are copies of the source ISO kernel, and update bundles stage only files under `/slots/<slot>` (8 files, 16 KiB pool), so delivering a different kernel image through updates is not implemented yet; slot-preferred `.nexe` lookup under `/slots/<slot>` is implemented but not yet exercised by a runtime scenario. Update bundles remain SHA-256 checked only, without update-signature or ABI/downgrade enforcement, and recovery remains a normal-boot service. The owner confirmed keeping `KERNEL-V1-READINESS.md`, `LINKER-BUILD-K4-GRAPHICS-VALIDATION-REPORT.md` and `PHASE-3-CLOSEOUT.md` (D-118); the installed A/B entry decision is recorded as D-120.

### Disk-backed `.nexe` loading, verified install flow and Lumel note (2026-12-20)

- The clean candidate ISO `b2afb121638e6de3ad7c8bc3a7392f2db0600bd4a1f26efee9939ce6f523ef1c` (21,483,520 bytes) built from commit `6acd7ba968802f7dd870ec75d8c9c26bd9dbbcfd` (`source_dirty: false`) passed the seven-test QEMU/OVMF boot suite and all ten runtime acceptance scenarios (`logging`, `ui`, `update`, `recovery`, `usb`, `window`, `audio`, `network`, `install`, `disk-nexe`) on the same ISO. The `install` scenario drove the native installer by keyboard through typed `INSTALL` confirmation, wrote and verified 39 payload files on the ESP, SystemA and SystemB, wrote the GPT and formatted ESP, Recovery and Data, booted the installed target disk alone under OVMF, completed first-run setup with persisted account and settings, loaded `setup.nexe` and Help from the installed disk through the signed disk-backed path, and skipped setup on the second boot. The `disk-nexe` scenario launched the signed Help executable from a FAT32 disk and rejected a tampered copy with a hash mismatch, no launch and no embedded fallback; the supervisor then returned to the neutral session. Except for the documented installer ISO boot memory-only status 23 fallback (the installer ISO has no writable volume until the installer formats the target), run logs contain no `[RUNTIME-LOG] persistence failed` or `failed component=` markers.
- The kernel now verifies and launches signed `.nexe` containers from the installed FAT32 partition through the existing embedded development trust root, purpose, metadata and payload-hash checks; an absent file or unreadable disk/GPT/FAT volume uses the embedded copy, and a file present at the expected path that fails verification is rejected fail-closed. The installer source stream reuses one file handle so all 39 payload files fit the bounded read-only FAT mount.
- Documentation: the owner's report decisions were applied (`CI-REPAIR-REPORT.md`, `K4-COMPLETION-REPORT.md` and `KERNEL-HARDWARE-VALIDATION-PLAN.md` removed; unique procedures merged into the active hardware checklist; approved reports kept; JavaScript and TypeScript documentation kept separate). A concise Lumel entry was added to `LANGUAGE-AND-TOOLCHAIN-PLAN.md`: Lumel is a separate language project under active development, is not implemented or used by NOVA OS, and compatibility may be revisited when it is mature.
- Local checks passed on the final source tree: formatting, 2,006 workspace tests, 11 devtools tests, 173 Python tooling tests (1 skipped), host and freestanding Clippy plus the four kernel-feature Clippy variants, `nova verify`, `nova links`, badge check and Markdown lint (121 files).
- CI run `50651989010` for `6acd7ba` passed all six jobs: consolidated QEMU boot validation on Windows and Linux, host checks on Ubuntu, macOS and Windows, and FreeBSD tooling. The final documentation commit is checked by the same workflow.

### Runtime reliability, protocol and accuracy fixes (2026-12-19)

- Fixed intermittent runtime-log persistence failures (`STATUS_IO`, status 18).
  ATA command waits now use bounded time-based limits from the calibrated TSC
  instead of one fixed ~0.65 s cycle count: IDENTIFY 5 s, PIO read/write 10 s,
  CACHE FLUSH 15 s (2e9 cycles fallback when uncalibrated). A slow host cache
  flush no longer times out and drops a log record; the UI acceptance scenario
  passes with no dropped record.
- Hardened runtime acceptance: any scenario whose serial log reports
  `[RUNTIME-LOG] persistence failed` or a failed runtime-log write now fails.
  The network scenario starts independent UDP and TCP echo peers on the host
  loopback that QEMU user networking exposes as 10.0.2.2, and requires the
  guest's UDP and TCP echo round trips plus a DNS lookup against the
  DHCP-provided server to succeed. The result is no longer marked partial;
  IPv6/NDP/SLAAC remains library-only and is recorded as unverified.
- Corrected device inventory accuracy: the device catalog and kernel device
  list no longer claim AHCI or NVMe drivers that do not exist; ATA PIO remains
  the only implemented storage driver and AHCI/NVMe devices are reported as
  detected but unsupported. Kernel driver IDs now align with the catalog IDs.
- Updated the syscall reference for ABI `0x0410` calls 0-47 (calls 30-47 were
  previously undocumented), including record layouts, error statuses and
  permissions, without changing existing call numbers, layouts or versioning.
- Rotated the development-only embedded trust anchor
  (`assets/trust/nova-dev-root.pub`, new `key_id=1894866988`) because the
  previous external development key file was removed during log cleanup. The
  matching new private key stays outside Git at
  `D:/Nova OS logs/nova-dev-keys/nova-dev-root.key` (now the stable default
  path in `core/build.py`), and the CI secret `NOVA_DEV_SIGNING_KEY` uses the
  matching key. Production keys and the signing trust mechanism are unchanged;
  the preserved known-good ISOs still use the earlier development anchor.

### Pre-desktop runtime acceptance on the signed candidate (2026-12-19)

- Added live ring-3 application runtime logging: `services/runtime-log` writes
  JSON-line records to `/system/runtime-logs/<component>/runtime.log` on the
  writable system volume, with allowlisted component directories, Error /
  Warning / Info / Debug levels (default Info), a 128 KiB active-file cap,
  rotation at first log per service run and three previous runs (`.1`–`.3`).
  The Settings service persists `diagnostics.runtime_log_level` to
  `/system/runtime-log-level` and the Settings application exposes the row.
  Terminal, Files, Settings, System Monitor, Package Manager, Help, Setup,
  the supervisor and boot-summary records use it; failures are swallowed so
  logging cannot crash the OS. `core/runtime_logs.py` reads the FAT volume and
  mirrors logs into the in-repository `runtime-logs/` tree.
- Added `services/update` (A/B slot staging from a bundle file with SHA-256
  verification, request markers, boot-attempt and rollback metadata,
  `fault=stage-write` fault injection) and `services/recovery` (metadata
  repair, slot restore, user-data preservation and result reporting). These
  are metadata and file-staging state machines: the update bundle is checked
  by SHA-256 only, staged files are capped at 8 files x 16 KiB, and the real
  Limine boot entry or kernel is not switched. Recovery runs as a normal-boot
  service consuming `/system/recovery/request`, not as a separate boot mode.
- Kernel boot now verifies embedded signed `.nexe` containers (Ed25519,
  purpose, metadata and payload hash) and spawns startup, the six applications
  and window-test from verified payloads; the boot self-test reports accepted
  and rejected (tampered, missing, truncated, invalid-purpose) cases. Setup and
  installer containers are embedded and build-validated, but their signed
  spawn was not observed on the clean ISO.
- Runtime acceptance (`core/runtime_acceptance.py`) runs `usb`, `window`,
  `ui`, `logging`, `recovery`, `audio`, `update` and `network` in QEMU/OVMF.
  On 2026-12-20 the network scenario passes fully (see the final validation
  entry above), including UDP/TCP echo against host echo peers and DNS
  resolution; IPv6 is not implemented at runtime. Installer media
  write/completion, installed-disk boot, first-run setup and
  account creation were not re-verified on this signed runtime path. Physical
  hardware, audible playback and a disk-backed `.nexe` loader remain
  **NOT RUN** or unimplemented; see [PROJECT-STATUS.md](PROJECT-STATUS.md).

### Post-interview runtime log, signed ISO and hardware update (2026-12-18)

- Established the owner-approved application runtime log layout inside the
  repository under `runtime-logs/`, with per-component directories, shared
  `startup/`, `system/` and `session/` areas, and policy for persistence,
  verbosity, 128 KiB rotation and three previous runs. This is a policy and
  directory layout only: no live ring-3 file logger, Settings verbosity
  control or host mirroring is implemented yet. Development logs remain under
  `D:\Nova OS logs`; no application runtime logs are written there by policy.
- Added signed native `.nexe` and `.npkg` packaging to the production ISO,
  including root `/startup.nexe`, `/system/setup.nexe`,
  `/system/installer.nexe`, `/system/apps/org.nova.*.nexe` and
  `/system/packages/org.nova.*.npkg`. The build extracts and verifies the
  signatures with the trust policy. CI stages the existing external key from
  the repository secret `NOVA_DEV_SIGNING_KEY`; no private key is committed.
- Corrected HDA capability register width and enabled PCI memory decode and bus
  mastering for HDA/e1000e. QEMU/OVMF now logs `[HW] Audio device bound (Intel
  HDA)`, `[AUDIO] Ready 48000Hz stereo PCM16` and the off-by-default chime
  message. Added bounded storage-busy retries to the audio service's setting
  read; with `/system/startup-sound` set to `enabled=1` on a disposable FAT
  disk, a QEMU/OVMF run logged `frames=480000 bytes=1920000` playback and the
  WAV backend captured non-zero PCM. Audible physical-hardware playback remains
  **NOT RUN**.
- Wired installer launch in the supervisor with source/target capability
  handoff, extended ATA to primary master and slave, and added a cached streaming
  FAT read cursor. QEMU installer testing reaches target/source detection and
  confirmation, but full write, completion and installed-disk boot are not yet
  verified because ATA PIO write progress is too slow for the test window.
- Runtime signed `.nexe` spawn acceptance/rejection, update and recovery
  end-to-end runtime paths, USB keyboard/pointer delivery and installed-disk
  boot remain **NOT RUN**; see [PROJECT-STATUS.md](PROJECT-STATUS.md) for the
  evidence breakdown and remaining limits.

### Pre-desktop runtime integration update (2026-12-18)

- Fixed concurrent storage startup by using a PID-unique write-probe file and
  bounded retries on busy or state errors. Settings, Accounts and Package
  Manager now mount the writable FAT32 volume in QEMU.
- Fixed the first-run setup layout, focus order and key draining. QEMU/OVMF
  verified setup through account, region, display, privacy, audio, review and
  applying; owner accounts, the settings snapshot and
  `/system/setup-complete` persisted across reboot.
- Raised the Package service stack to 96 pages after a saved-package decode
  overflow; reboot now loads the package database and reaches ready.
- Corrected the application linker base to `0x6000000000`. Files, Settings,
  System Monitor, Package Manager, Help and the two-window test each mapped a
  frame and closed cleanly with exit status 0 under QEMU/OVMF.
- Moved hardware MMIO windows into one shared PML4 slot (`0xffffe00000000000`)
  and shared it into user address spaces. Virtio-net now completes DHCP, ARP
  and ICMP in QEMU without a kernel fault. xHCI enumerates both a USB keyboard
  and a USB mouse. HDA initialization still fails at command rings, so the
  audio service reports unavailable and startup chime stays skipped.
- The HDA capability probe now reads the byte-wide version registers, and
  PCI memory decode/bus mastering is enabled for HDA and e1000e. Hardware
  testing remains QEMU-only; physical hardware and audible playback are
  **NOT RUN**. Installer runtime, signed `.nexe` spawn, update and recovery
  end-to-end tests remain outstanding.

### FreeBSD validation repair, badge audit, ISO layout and CI reliability (2026-12-18)

- Reorganized local ISO artifacts under the three sibling directories
  `build/production/`, `build/testing/` and `build/known good ISO/`.
  `build/testing/` holds the current and previous testing ISO, manifest,
  checksum and validation record; `build/known good ISO/` preserves both
  existing known-good ISOs with JSON manifests and checksums; and
  `build/production/` is reserved for an owner-approved public release and
  currently has no ISO. All existing ISO hashes were preserved during
  migration; no candidate was promoted or reclassified as a production
  release. The final clean rebuild replaces the testing ISO, manifest,
  checksum and validation record together; those files under `build/testing/`
  are authoritative for the current hash and source commit.
- Repaired the FreeBSD VM tooling check: the action's rsync preserved host
  ownership while commands ran as root in the guest, so Git rejected
  `git ls-files`; link checking also silently fell back to walking files.
  The job now configures the workspace as a Git safe directory in the guest,
  prints environment and commit identity, verifies the checked-out commit, and
  runs compileall, CLI help, links and verify twice. Link and media checks
  reject an unreadable tracked-file list. The job is a blocking required check
  after verified success; its scope remains FreeBSD VM Python tooling and
  repository checks only, not a native FreeBSD Rust build or QEMU boot.
- Corrected validation badge semantics: `validation-overall.svg` now shows
  `COMPLETE VALIDATION` as the aggregate of all six tracked validation jobs
  plus workflow completeness, so a failed tracked job cannot look green. A new
  `validation-workflow.svg` badge separately shows GitHub's actual workflow
  conclusion; host, QEMU/OVMF and FreeBSD results remain separately visible.
  The badge workflow commits only `assets/badges` changes (including untracked
  files) and keeps its concurrency and anti-loop guards.
- Corrected protected `tools/README.md` under an explicit owner exception to
  name the current testing path and the seven-test QEMU suite, and updated
  status, ISO, testing, FreeBSD, badge and evidence documentation for the new
  layout and behavior. Physical hardware and audible startup playback remain
  **NOT RUN**.

## 2026-12-17 state record

NOVA OS is an experimental, pre-1.0 x86-64 operating system. It is **not** a
usable general-purpose OS. Kernel v1 targets its declared single-processor,
QEMU-supported profile. Physical-hardware verification is outstanding.

### Single production boot entry, isolated diagnostics, startup optimization and cleanup (2026-12-17)

- Made the production ISO contain one Limine 12.11.3 entry named `NOVA OS`
  (`default_entry: 1`, `timeout: 0`) and one normal kernel
  `/boot/limine/nova-kernel`, with no 15 s menu wait. Diagnostic kernels are
  isolated: the suite runs seven sequential tests (`normal`, `storage_probe`,
  `exception`, `page_fault`, `block`, `driver`, `dma`). Normal, driver and DMA
  boot the production ISO (`normal` attaches no disk); the other four build
  temporary single-entry images outside the repository and clean them up.
- Removed the ordinary storage probe from production boot. The supervisor now
  starts the startup overlay and trusted storage service, queries
  `STORAGE_OP_VOLUMES` once over IPC, reports real volumes/no-device/unavailable
  state and continues. Probe code and service ID are compile-time gated behind
  the kernel `storage-probe-test` feature; the probe remains under
  `tests/probes/storage-probe/` and runs only in the isolated `storage_probe`
  diagnostic with a disposable three-volume disk.
- Packaged only explicit runtime assets in the ISO:
  `/assets/audio/startup/startup-chime.wav`,
  `/assets/fonts/spleen/{spleen-8x16.bdf,LICENSE,AUTHORS}`. Branding, badges,
  docs and README files are excluded. The manifest records `kind:
  production-iso`, the single entry and validated runtime assets.
- Replaced the old startup chime with the original NOVA startup WAV (2.0 s,
  48 kHz stereo PCM16, 384,044 bytes, SHA-256
  `d3abc727c9794e97381be4351ac3db801656fa3bfecf2a4be48e73007ee3da0e`; no
  generator script in the repository; disabled by default; settings preserved).
  Only the host-testable `nova-audio` core exists; audible playback is not
  implemented or validated.
- Optimized startup: `PageTableFrameStore` caches validated table bases and
  ACPI validates each ECAM window in one pass (ECAM probe measured about 19.5 s
  -> 4.85-5.27 s on the Windows TCG host); the startup overlay uses dirty-band
  presentation for progress changes and holds the completed frame about 1.0 s
  (hold reduced from 1.5 s). On the final clean candidate build the measured
  QEMU launch-to-Terminal-prompt time improved from 42.871 s to 19.718 s (an
  intermediate optimized provisional run measured 20.616 s); see
  [BOOT-PLAN](documentation/boot/BOOT-PLAN.md) for the five-stage table and
  environment. QEMU TCG is not physical hardware.
- Language badge percentages now use exact integer arithmetic, one decimal and
  round-half-up formatting matching GitHub's display precision while keeping
  the complete byte inventory; positive values rounding to zero show `<0.1%`,
  zero bytes show `0%` and total zero shows `unavailable`. `data.json` bytes
  are unchanged; the existing badge workflow refreshes after validation on
  `main`; rounding tests were added.
- Added genuine completed-startup screenshot `media/screenshots/boot/boot-normal.png`
  (8,028 bytes, SHA-256
  `7f1ee39a86b94ce1372fcda98c43a450649bdd1724e35b89c7b5211c9b3107b0`) and
  updated boot/ISO/storage/testing/status/media documentation. `nova clean`
  now removes `core/__pycache__` by default and `--include-target` removes
  `target/` and `devtools/target/` while preserving all candidate/known-good
  artifacts and evidence.

Final validation on committed source `606de54701898a11af4f5f0883afc753a04b5429`: the clean candidate ISO is 10,110,976 bytes, SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04` (`source_dirty: false`), and all seven sequential QEMU tests passed (`normal`, `storage_probe`, `exception`, `page_fault`, `block`, `driver`, `dma`). Local host checks passed: 1,757 workspace tests across 70 test binaries, 138 Python tooling tests, formatting, host/freestanding and four kernel-feature Clippy configurations, `nova verify`, links, badge check and Markdown lint. CI results for the pushed stabilization commit are checked in GitHub Actions and recorded in [PROJECT-STATUS.md](PROJECT-STATUS.md). Physical hardware is **NOT RUN**; audio playback is **NOT RUN**.

### Capability, IPC, read-only storage service and complete language reporting (2026-12-17)

> Note: the ordinary-boot storage-probe behavior described in this historical
> entry is superseded by the stabilization entry above; production boot no
> longer launches the probe and the probe is an isolated diagnostic test.

- Added ABI `0x0410` calls 17-27 with versioned four-argument records:
  per-process generation-tagged handles, explicit object types and rights,
  bounded synchronous copy-through IPC (Option A), one-shot reply handles,
  timeout/cancellation/peer-death handling, read-only block access and trusted
  service start. Calls 0-16, fixed layouts and the four-entry process snapshot
  are unchanged; `SYS_EXIT` now rejects top-five error-range statuses so exit
  and error values cannot collide.
- Added the minimal ring-3 supervisor, trusted ring-3 storage service and
  ordinary storage probe on ordinary boot (later moved to isolated diagnostic
  testing; see the stabilization entry above). The kernel grants a read-only block
  handle only to the storage service; the probe exercises 3 volumes, 3
  directories, 10 reads and 21 negative checks over IPC, and ordinary clients
  never receive block handles. The filesystem remains read-only; disk-backed
  ELF loading is not implemented.
- Reconciled the memory budget from the candidate ELF and QEMU logs: 1,060-page
  kernel image including embedded ELFs, 256 separately allocated heap frames,
  280-frame baseline and 398-frame normal steady state. Only the trusted
  storage service uses an explicit 8-page stack; existing process, task,
  frame, table, heap and loader limits are unchanged.
- Added a generated language panel (`assets/badges/generated/languages.svg`)
  rendered from the complete GitHub Languages API byte counts by the existing
  badge workflow. It lists every detected language, including PowerShell,
  Shell and Linker Script below GitHub's 1% threshold.
- Removed redundant host tooling: the `report` toolchain command and its
  launchers/tests, plus `core/test_repository.py` whose `.gitkeep` check moved
  into `core/verify.py`. Kept capture, media, link, badge, reporting and
  language-classification tooling with their unique NOVA responsibilities.

Validation for that historical milestone: see [PROJECT-STATUS.md](PROJECT-STATUS.md)
for the recorded candidate ISO size, SHA-256, local check counts and the
then-defined six-entry QEMU/OVMF results. Physical hardware is **NOT RUN**.

### Scheduler blocking and sleeping milestone (2026-12-16)

- Added the shared `nova-sched` policy crate and kernel integration for
  explicit Ready, Running, Blocked and Sleeping task states, a fixed
  `KeyboardInput` wait descriptor, timed sleeps, a dedicated idle stack and
  round-robin timer preemption with EOI before any switch.
- `SYS_KEY_READ` now blocks the Terminal task when the keyboard queue is empty
  instead of spinning with scheduler mutation suppressed. The keyboard IRQ
  only queues an event and wakes the exact blocked owner. Resume context
  revalidates ownership, process state, address space and writable user range
  before peeking, copying and popping; a copy fault keeps the event queued and
  revocation returns `ERROR_PERMISSION`.
- Parent exit/fault cleanup now cancels blocked and sleeping descendant waits,
  clears the slot and rejects stale wakes. Tests cover immediate read, blocking
  input with a survivor task, copy fault, revocation, blocked-frame corruption,
  sleep timer, wait idle, cleanup while sleeping, cleanup while blocked and
  MXCSR rejection. A test-only 250-tick fallback keeps manual boots from
  hanging; the QEMU harness rejects the fallback marker.
- Fixed MSI destination addressing to use the validated bootstrap processor
  local APIC ID instead of hardcoded zero, required a running process in
  `SYS_WRITE`, and tightened harness key-injection timing and the driver/DMA
  phase-boundary handling.
- Updated scheduler, keyboard, process, syscall, security, testing, completion,
  readiness, status, roadmap, ISO/evidence and media documentation, and redrew
  the `keyboard-ownership.svg` and `process-lifecycle.svg` conceptual diagrams.

Validation on the current tree: 1,214 workspace tests, 114 Python tooling
tests, formatting, host/freestanding/kernel-feature Clippy, `nova verify`,
links, badge check, Markdown lint and `git diff --check` passed. The six-entry
QEMU/OVMF suite passed on 2026-12-16 against clean candidate ISO
`build/testing/nova-os-uefi-candidate.iso` (23,678,976 bytes, SHA-256
`f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`) built from
`2080ca0`; the candidate is unpromoted and the known-good ISO remains
18,962,432 bytes, SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
Physical hardware is **NOT RUN**.

### Editor target, freestanding linker and repository tooling cleanup (2026-12-16)

- Configured `.vscode/settings.json` so rust-analyzer analyzes and runs Clippy
  for `x86_64-unknown-none` without forcing host crates or host tooling onto
  the freestanding target.
- Hardened `kernel/build.rs`: every direct userland rlib and ELF build uses
  `x86_64-unknown-none`, a host-target kernel build is rejected, ELF links use
  `rust-lld` with the target-supplied GNU linker flavor, and each output is
  validated as an ELF64 x86-64 executable.
- Fixed `scripts/windows/Test.ps1` to exclude `nova-kernel` from host tests and
  aligned `scripts/unix/run-host-checks.sh` with the freestanding Clippy
  variants.
- Removed the obsolete tracked-file reporting tool, its CLI command, tests,
  generated report, CI step and documentation references. The unrelated
  `.gitkeep` placeholder invariant is preserved in `core/verify.py`.

Validation at that milestone: 1,201 workspace tests, 94 Python tooling tests,
formatting, host/freestanding/feature Clippy, Windows security-probe ELF build,
`nova verify`, links, badge check, Markdown lint and `git diff --check` passed.
The embedded userland ELF hashes are unchanged, so the `1af5432` candidate and
known-good ISOs were not rebuilt or changed.

### Terminal information commands, custom badges, language docs and media audit (2026-12-16)

- Added ABI `0x0410` with four bounded read-only syscalls (`SYS_SYSTEM_INFO`,
  `SYS_MEMORY_INFO`, `SYS_PROCESS_INFO`, `SYS_UPTIME_INFO`) and real Terminal
  commands `system`, `memory`, `processes` and `uptime`. All ten commands share
  one registry; unavailable data prints as unavailable, not zero. The ring-3
  probe now covers 43 malformed/unauthorized checks, and the normal QEMU entry
  verifies every command output and marker.
- Replaced the legacy badges with 30 custom NOVA SVG badges (15 static under
  `assets/badges/static/`, 15 generated under `assets/badges/generated/`), a
  tracked `data.json` snapshot, `core/badges.py`, `core/test_badges.py` and the
  `.github/workflows/badges.yml` refresh workflow. Old `nova-*.svg` badges were
  removed. The root README contains the complete collection; subsystem docs use
  only relevant groups.
- Removed the redundant generated language-reporting system: deleted
  `core/languages.py`, `documentation/LANGUAGES.md`, `scripts/unix/languages.sh`
  and the CLI/CI/test/script references. Added `documentation/languages/README.md`
  and 18 dedicated language pages, corrected `.gitattributes` to valid Linguist
  language names using hyphenated multi-word aliases, and documented that
  `.gitattributes` classification does not mean language support.
- Added six conceptual subsystem diagrams under `media/diagrams/`, moved the
  Terminal screenshot to `media/screenshots/terminal/terminal-qemu-ovmf.png`
  and recaptured it for ABI `0x0410`, added genuine `help` and information-command
  captures, and added complete serial, host-test, Python-test, manifest and QEMU
  validation evidence under `media/evidence/`. No video was added because the
  screenshots and logs show the static behavior clearly.
- Added an offline media-integrity check to `core/verify.py` and the Python test
  suite; rewrote `media/README.md` and `documentation/reports/EVIDENCE-INDEX.md`;
  updated README, status, roadmap, testing, ISO, hardware, Terminal and subsystem
  documentation.
- Follow-up audit fix: removed the redundant concurrent-scheduler gate from the
  read-only information syscall validation so any active ring-3 process with a
  live address space can call 13-16, added a Git-less filesystem fallback to the
  media-integrity check, exposed the shared Markdown mask helper, removed the
  unused media CLI entry, and captured clean Python test output. The candidate
  was rebuilt from clean `1af5432` and the six-entry QEMU suite was rerun.

Validation for `1af5432`: 1,201 workspace tests passed (`cargo test --workspace
--exclude nova-kernel -j 1`), 112 Python tooling tests passed, formatting,
host/freestanding/feature Clippy, `nova verify` (including media integrity),
links, badge check, Markdown lint and `git diff --check`
passed. The six-entry QEMU/OVMF suite passed on 2026-12-16 against clean
candidate ISO `build/testing/nova-os-uefi-candidate.iso` (23,191,552 bytes,
SHA-256
`48e07d2617e620007a59ae850a08f57baad8a05791c6e732f7811f37c66b4d2a`); the
candidate is unpromoted. The known-good ISO remains 18,962,432 bytes, SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
Physical hardware is **NOT RUN**. The pushed commit's CI result is tracked by
the validation badges and GitHub Actions; baseline `226c515` passed run
`49840335323`.

### Terminal security, isolation and reliability hardening (2026-12-16)

- Added kernel-granted single-owner surface and keyboard capabilities with
  `ERROR_PERMISSION` denial for valid unauthorized requests, and expanded the
  ring-3 probe to malformed and unauthorized syscall checks (now 43 checks with
  the read-only information calls).
- Added compile-time Terminal exit and intentional contained-fault variants with
  cleanup, survivor scheduling, orphan subtree reaping and saved-slot frame
  containment checks. The normal boot runs them before launching the real
  Terminal.
- Added updated QEMU markers and assertions. The existing two exact vector-0xd
  containment checks are retained alongside the explicit vector-0xe fault.

### Native Terminal MVP (2026-12-16)

- Added the native NOVA Terminal as a persistent full-screen ring-3 process
  launched after boot self-tests. The host-tested `crates/terminal` core
  provides parsing, one command registry, session/screen/editor/history and the
  Spleen 8x16 ASCII glyph table; `kernel/build.rs` builds the static
  `userland/terminal` ELF and embeds it in the kernel.
- Added ABI `0x040f` display and input calls (`SYS_SURFACE_INFO`,
  `SYS_SURFACE_PRESENT`, `SYS_KEY_READ`), a kernel display service with bounded
  XRGB8888 rectangles, and a persistent PS/2 keyboard service with Ctrl+Alt+T
  single-instance focus. ABI `0x0410` retains these calls and adds the four
  read-only information calls.
- Added Spleen 8x16 2.3.0 (BSD-2-Clause, Frederic Cambus) under
  `assets/fonts/spleen/` with licence, attribution and reproducible bitmap
  conversion. Genuine Terminal captures are under `media/screenshots/terminal/`.
- Limits: one keyboard queue and one surface/input owner; no `date`, `reboot`,
  `shutdown`, scrollback paging, caret blink, tabs, mouse, filesystem commands,
  external command loading, desktop/compositor or physical-hardware validation.

### Kernel-foundation closeout (2026-12-15/16)

- Kernel v1 is committed on `main`; the kernel-foundation completion pass is
  recorded at `6bc1900` with its own candidate ISO and validation run in the
  historical reports. That record is superseded for current repository evidence
  by the candidate and validation record above.
- No physical-hardware validation exists. SMP, IOMMU, KPTI, demand paging,
  copy-on-write, writable filesystems, general VFS/file syscalls, disk-backed ELF
  loading, networking, audio, GPU acceleration and desktop remain deferred.
