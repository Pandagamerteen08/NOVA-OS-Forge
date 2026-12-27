# NOVA OS Testing Strategy

## General rule

Every subsystem must define what is tested, how it is tested, and what a
passing result means. A successful build is not proof of runtime correctness.
A host test is not a QEMU boot, and a QEMU boot is not physical-hardware proof.
State every check as **PASS**, **FAIL** or **NOT RUN**.

## Current evidence status (2026-12-27)

| Category | Status |
| --- | --- |
| QEMU-tested (2026-12-27 I-1 closure follow-up candidate, built from clean `07e4c1b`) | **PASS (unpromoted candidate)** — candidate ISO `bebbec0cf5f0c0f7ed0ac336633591f33c4ea3dcc9d466c65bc0ee34a7f57069` (21,901,312 bytes) built from commit `07e4c1b067cbe402ae559eec66479deef3d2e8bc` with `source_dirty: false` passed all eight boot tests at the default 180 s timeout (`boot-suite.log`, `boot-all-report/`; exit 0). The validation record flags `source_dirty: true` because two documentation files were uncommitted while the suite ran; the ISO, manifest and checksum come from the clean commit. Runtime acceptance on this ISO is in `D:/Nova OS logs/ipc-i1-20261227/runtime-summary.txt` (started after the boot suite; not complete at the time of this record). |
| Diagnostic QEMU-tested (2026-12-27 I-1 closure follow-up) | **PASS** — `python core/cli.py boot-test --storage-write-test --report-dir "/d/Nova OS logs/ipc-i1-20261227/storage-write-report"` exit 0; all three `storage_write` boots passed and boot 1 printed `[STORAGE-WRITE] queued ipc revocation=pass identity=unauthenticated transfer=pass generation=advanced`; log `D:/Nova OS logs/ipc-i1-20261227/storage-write.log`. |
| Host-tested (2026-12-27 I-1 closure follow-up, commit `07e4c1b`) | **PASS** — 2,076 workspace tests across 70 test suites (`nova-security` 54 including four delivery-identity tests, `nova-service-manager` 55 including five `DiscoveryRetry` tests), 11 devtools tests, 174 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify` (125 Markdown files), `nova links`, Markdown lint (125 files), `git diff --check`; logs under `D:/Nova OS logs/ipc-i1-20261227/verify/`. |
| Audit follow-up (2026-12-27 I-1 closure) | One read-only audit of `5bdd765..07e4c1b` found no Critical or High finding; residuals recorded in `CHANGELOG.md` (validation-record dirty flag, fixture timing assumption, defense-in-depth rejection paths without a separate runtime regression, clockless retry count 16 instead of 15, shared-policy link footprint). |
| QEMU-tested (2026-12-27 earlier clean candidate, built from `0cd8bad`, preserved as `nova-os-uefi-previous.iso`) | **PASS** — final candidate ISO `76b390a220a7284ed65c59c827c7a0275852644031181f3579937250d715318e` (21,870,592 bytes) built from commit `0cd8badf0967a80aa97c3ed6ab19f6ba3bbf6c62` passed all eight sequential boot tests at the default 180 s timeout (`boot-suite-final-76b390a2.log`; validation record all eight `passed`) and all eleven runtime acceptance scenarios on this ISO (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`; all exit 0; `install` `ok: true`, all checks `PASS`, `iso_sha256` matches; run alone; logs `acceptance-76b390a2-*.log`). Evidence under `D:/Nova OS logs/final-evidence-predesktop-20261227`. |
| Host-tested (2026-12-27 follow-up source `a4e6d0e`; same code as `0cd8bad`, docs-only and badge-only commits follow) | **PASS** — 2,068 workspace tests across 70 test suites, 11 devtools tests, 174 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify` (125 Markdown files), `nova links`, Markdown lint (125 files), `git diff --check`; logs under `D:/Nova OS logs/final-evidence-predesktop-20261227/host-final-008f84a4/`. |
| QEMU-tested (2026-12-27 prior clean candidate `a4e6d0e`, preserved as `nova-os-uefi-previous.iso`) | **PASS** — candidate ISO `008f84a4fd685c9a65b7b3ebf564d12da65a4399ecec5f02672805cbf41d194f` (21,870,592 bytes) built from commit `a4e6d0ec5dc5fb0a2c0ab6ac85a6f0da85317cae` passed all eight sequential boot tests at the default 180 s timeout (a first run hit the timeout in `storage_write` boot1 under host load; clean rerun `boot-suite-final-008f84a4-rerun.log` passed 8/8) and all eleven runtime acceptance scenarios (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`; all exit 0; `install` `ok: true`, all checks `PASS`; host validation overlapped the final minutes of the install read-back phase). Evidence under `D:/Nova OS logs/final-evidence-predesktop-20261227`. |
| CI-verified (2026-12-27 `0cd8bad`) | **PASS** — GitHub Actions run `52147126646` for `0cd8bad` passed all six jobs: Host checks (ubuntu-latest, macos-latest, windows-latest), Consolidated QEMU boot validation (Windows, Linux) and FreeBSD tooling check. Later badge-only `[skip ci]` commits `6ef40f2`, `e405916`, `7523f19` touch only `assets/badges/` (badge runs `52147176727` and `52147978035` succeeded; `52147131029` cancelled). This final documentation follow-up is CI-tracked in GitHub Actions. |
| Independent audit (2026-12-27) | Read-only audit of `d3ff785..a4e6d0e` and the recorded evidence found no open Critical or High finding; Medium documentation findings applied. Open residuals: queued-IPC revocation window (I-1), no deterministic test for the `find_writable_volume` retry bounds, README static-badge alt text, pull-request template wording. |
| Host-tested (2026-12-26 FS-1 pre-commit review and candidate rebuild) | **PASS** — 2,063 workspace tests across 70 test suites (35 unit-test binaries and 35 doc-test suites), 11 devtools tests, 174 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify` (125 Markdown files), `nova links`, Markdown lint (125 files), `git diff --check`, and the new `rebinding_a_user_parent_lowers_previous_generation_children` host test; logs `commit-host-checks.log`, `commit-devtools.log`, `commit-storage-clippy.log` and `commit-verify.log`/`commit-links.log`/`commit-badges.log`/`commit-markdownlint.log`/`commit-diffcheck.log` under `D:\Nova OS logs\final-evidence-identity`. |
| QEMU-tested (2026-12-26 FS-1 pre-commit candidate, uncommitted) | **PASS (uncommitted work, dirty tree)** — testing candidate ISO `36c4506d798112b308db2111462b8735fdcde509e040f69f26b1ec41d3fd9782` (21,164,032 bytes) built from commit `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`) passed all eight sequential boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) in `commit-boot-suite` with the default 180 s timeout and all eleven runtime acceptance scenarios under `commit-acceptance`; `storage_write` verified the kernel last-authority revocation marker; evidence under `D:\Nova OS logs\final-evidence-identity`. |
| CI-verified (2026-12-26 FS-1 pre-commit tree; historical) | **NOT RUN for that uncommitted tree.** The committed FS-1 tree at `f1471a05` passed GitHub Actions run `52036619416` with all six jobs successful; later `[skip ci]` badge-refresh commits are not CI-validated code changes. |
| Host-tested (2026-12-23 FS-1 final independent re-audit; historical record) | **PASS** — 2,062 workspace tests across 70 test binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify` (124 Markdown files), `nova links`, Markdown lint (125 files including the untracked FS-1 acceptance report), `git diff --check`, and the final-audit `CallerIdentity::is_system_service` and `revoke_all_users` host tests; logs `reaudit-host-checks.log` and `reaudit-devtools.log` under `D:\Nova OS logs\final-evidence-identity`. |
| QEMU-tested (2026-12-23 FS-1 final independent re-audit, uncommitted; historical record) | **PASS (uncommitted work, dirty tree)** — testing candidate ISO `fc8ef656967e40135e575f39aaefec82d9445e75fb89896439f64558f4f220c8` (21,166,080 bytes) built from commit `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`) passed all eight sequential boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) in `reaudit-boot-suite` and all eleven runtime acceptance scenarios under `reaudit-acceptance`; `storage_write` verified the kernel last-authority revocation marker; evidence under `D:\Nova OS logs\final-evidence-identity`. |
| CI-verified (2026-12-23 FS-1 final independent re-audit; historical record) | **NOT RUN** — the FS-1 changes were uncommitted and had no GitHub Actions run. |
| Host-tested (2026-12-22 FS-1 identity final acceptance; historical record) | **PASS** — 2,061 workspace tests across 70 test binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify` (124 Markdown files), `nova links`, Markdown lint (125 files including the untracked report) and `git diff --check`; host-check log at `D:\Nova OS logs\final-evidence-identity\identity-host-checks-5.log` (exit 0). |
| Host-tested (2026-12-22 pre-identity FS-1 audit-fix work record) | **PASS** — 2,031 workspace tests across 70 test binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and five kernel-feature Clippy configurations (`block-test`, `exception-test`, `page-fault-test`, `storage-probe-test`, `storage-write-test`), `nova verify`, `nova links`, Markdown lint (124 files) and `git diff --check`. |
| Host-tested (2026-12-20 record) | **PASS** — 2,012 workspace tests, 11 devtools tests (`cargo test --manifest-path devtools/Cargo.toml`, 11 passed on 2026-12-20), 173 Python tooling tests (1 skipped), custom badge check, formatting, host/freestanding and four kernel-feature Clippy configurations, `nova verify`, `nova links` and Markdown lint (121 files). The earlier 2026-12-18 record (1,757 workspace tests, 161 Python tooling tests) remains historical. |
| QEMU-tested (2026-12-22 FS-1 identity final acceptance, uncommitted; historical record) | **PASS (uncommitted work, dirty tree)** — the testing candidate ISO `ab8ae041c9788a351a6b0ce67f3e16fa538e0e052538ac1f1a6c17dd9550903d` (21,161,984 bytes) built from commit `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`) passed all eight sequential boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) in `final-boot-suite-2`; `storage_probe` reported `volumes=5, dirs=4, reads=10, negative=30` and `partitions=8 mounted=5 unrecognized=2 slot_limit=1`. `storage_write` passed standalone (`final-storage-write-2`) and in the suite: the legacy streaming summary is unchanged (`volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2 faults=0 negatives=22`), the identity suite line is `auth=pass users=2 revoked=1 stale=rejected foreign=rejected invalid=rejected admin=ok negatives=38 principal_revoke=pass`, the accounts runtime fixture reports `accounts bootstrap=pass negatives=2` and `accounts runtime auth=pass owner=created lock=pass unlock=pass signout=pass negatives=6`, the dead first-probe directory handle was reaped (`[STORAGE] reaped dead owner handles: 1`) before the verifier probe and clean unmount, and `STORAGE_STATS` reported `stack=51872 stack_limit=81920 samples=11975 static=43568 static_limit=65536 cache=0 open_files=4 open_dirs=2 reply=7200 partitions=6 volumes=2`; boot 2 reported `REBOOT volumes=2 files=2 bytes=73024`; the fault boot reported `retained=2 mounted=2 dirty=2` and `volumes=2 failed_mutations=2 failed_flushes=4 refused_unmounts=3 negatives=10`. Host checks passed: 2,061 workspace tests across 70 binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32 badges, formatting, host/freestanding and five kernel-feature Clippy configurations, `nova verify` (124 Markdown files), `nova links`, Markdown lint (125 files, including the untracked FS-1 acceptance report) and `git diff --check`. One fresh independent audit pass found no unresolved Critical, High or Medium findings (fixed slot counts in `VOLUMES`/`VOLUME_ENUMERATE` remain a documented Low). Runtime acceptance passed all eleven scenarios on this candidate (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`), with logs under `D:\Nova OS logs\final-evidence-identity\final-acceptance` and `acceptance-*.log`. `boot-switch` and `install` passed in clean standalone reruns after two earlier `boot-switch` attempts under concurrent installer load failed transiently on `no writable volume` (logs kept in `failed-under-load`) and the first `install` attempt was interrupted before completion; the complete installer run reported `ok: true` and `PASS` for all installer, installed-disk, setup and persistence checks. `ui` logs show Files mapped normally with `[FILES] Storage unavailable; showing truthful empty state.` because apps start unauthenticated. The pre-identity record below remains historical. |
| QEMU-tested (2026-12-22 pre-identity FS-1 audit-fix record) | **PASS (uncommitted work, dirty tree)** — the final testing candidate ISO `177465fd748c7c5bd3c342ba296d7a2674281a59f33265d4713abc1c1434544e` (20,987,904 bytes) built from commit `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`) passed all eight sequential boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`). `storage_probe` reported `volumes=5, dirs=4, reads=10, negative=30` and `partitions=8 mounted=5 unrecognized=2 slot_limit=1`. `storage_write` passed three boots: boot 1 with `negatives=22`, six partitions (live read-write, unmounted, unrecognized, disabled, mount-failed and corrupt-NovaFS damaged), paged 71-entry FAT32 and 16-entry NovaFS directories including legacy `LIST_DIR` pagination, post-unmount enumeration with opcode-22 appends, distinct volume IDs and a changed writable disk; boot 2 read back both 36,512-byte files with identical volume IDs and an unchanged disk hash; the fault boot kept both mounts dirty and mounted after failed mutations and flushes, refused three unmounts including forced unmounts of the dirty FAT32 and NovaFS volumes, and verified global flush attempted volume 0 and continued to volume 1 with I/O errors. Runtime acceptance passed all eleven scenarios (`logging`, `ui`, `update`, `recovery`, `boot-switch`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `install`) on this candidate, with `install` reporting `ok: true` and all checks `PASS`; logs are under `D:\Nova OS logs\acceptance-auditfix`. The 2026-12-20 record below remains historical. |
| QEMU-tested (2026-12-20 record) | **PASS** — the clean candidate ISO `f78e70ae060546ca9ddfb80baca091eaa5581e06955d119d69afa8d6f66d98f8` (21,544,960 bytes) built from commit `8663b9de091dcc6a604076da7137a055928c11d2` (`source_dirty: false`) passed all seven sequential boot tests (`normal`, `storage_probe`, `exception`, `page_fault`, `block`, `driver` and `dma`) and the `update`, `recovery`, `boot-switch` and `install` runtime acceptance scenarios on the same ISO. `update` stages the inactive slot, switches the real installed `default_entry` to slot B, keeps it after a healthy boot and restores slot A on rollback, with the config checked on disk at every step, and confirms that staging with an invalid `default_entry: 7` configuration fails closed without activation and removes the staged file; `boot-switch` boots a disk-only OVMF ESP through the slot A kernel, stage switch, slot B kernel (`[BOOT] Kernel image: /boot/limine/nova-kernel-b`, `[BOOT] Boot slot: B`), healthy and idle slot B, then candidate failure, rollback restoring `default_entry: 1` and an idle slot A boot with user data preserved; `recovery` repairs corrupt metadata and syncs the boot entry to slot A (`[RECOVERY] boot-entry default=A`); `install` wrote and verified 40 payload files including the generated A/B configuration and slot B kernel copy, booted the installed disk through the slot A kernel, completed first-run setup with persisted account and settings and skipped setup on the second boot. The other runtime scenarios (`logging`, `ui`, `usb`, `window`, `audio`, `network`, `disk-nexe`) were not re-run for this change set; their last pass was on candidate `b2afb121638e6de3ad7c8bc3a7392f2db0600bd4a1f26efee9939ce6f523ef1c` (21,483,520 bytes, 2026-12-20 earlier record). Except for the documented installer ISO boot memory-only status 23 fallback (it has no writable volume until the target is formatted), run logs have no `[RUNTIME-LOG] persistence failed` or `failed component=` markers. Earlier 2026-12-17 baseline results for `606de54` and the `74a722a` eight-scenario record remain historical. |
| CI-verified (2026-12-22 FS-1 identity final acceptance) | **NOT RUN** — the FS-1 changes are uncommitted and have no GitHub Actions run. |
| CI-verified (2026-12-22 pre-identity FS-1 audit-fix record) | **NOT RUN** — the uncommitted pre-identity changes had no GitHub Actions run. The earlier 2026-12-20 record follows. |
| CI-verified (2026-12-20 record) | **PASS (at `8663b9d`)** — GitHub Actions run `50689112789` passed all six jobs: consolidated QEMU boot validation on Windows and Linux, host checks on Ubuntu, macOS and Windows, and the blocking FreeBSD tooling check. The workflow uses the `NOVA_DEV_SIGNING_KEY` secret for the development signing key. Earlier runs `50651989010` (`6acd7ba`), `50558720001` (`74a722a`), `50557330125` (`8a5c550`), `50201312949` (`4f60b4c`) and `49893573628` (`1e72a6b`) are historical. From 2026-12-18 the FreeBSD VM tooling check is a blocking required job, so a clean run requires all six jobs to pass and contains no advisory exception. |
| Physically hardware-tested | **NOT RUN** — all hardware checklist items remain open. |
| Pre-desktop input/session update (2026-12-18) | **PASS (local QEMU/OVMF, dirty-tree candidate)** — normal boot verifies startup overlay, real input status, neutral session, no automatic Terminal, seven ordered PS/2 pointer events (movement, left/right buttons, reverse movement, wheel), Ctrl+Alt+T explicit Terminal launch, all Terminal checks, Ctrl+Alt+Q close and return to a second neutral session. `PS2-MOUSE.md` and the testing notes below describe the checks. This does not cover the rest of the pre-desktop plan. |
| Deliberately deferred / still missing at runtime | A separately bootable recovery environment, automatic fallback for a candidate kernel that fails before the update service runs (Limine has no boot-attempt counter or fallback entry), package install/remove/rollback transactions, an OS-wide application login gate (accounts binds, revokes and authorizes caller sessions, but user-facing apps run unauthenticated until bound), accessibility service/TTS/scaling/localization, IPv6 runtime support, FS-2/exFAT and official foreign-format read/write and formatting, VirtIO block, AHCI/NVMe/USB mass-storage drivers (D-144), selectable installation profiles, production/development key separation and revocation enforcement, physical hardware validation, audible physical playback, GPU acceleration, SMP, per-CPU state, kernel threads, signals, KPTI, IOMMU confinement, demand paging, copy-on-write and the desktop shell. |

Markdown lint runs after documentation changes are staged.

## Current automated checks

The checks run locally and in the `NOVA OS Validation` workflow:

- Rust formatting: `cargo fmt --all -- --check`.
- Host check: `cargo check --workspace --exclude nova-kernel`.
- Freestanding check: `cargo check --workspace --target x86_64-unknown-none`.
- Host Clippy: `cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings`.
- Freestanding Clippy: `cargo clippy --workspace --target x86_64-unknown-none -- -D warnings`.
- Test-kernel Clippy: `block-test`, `exception-test`, `page-fault-test`,
  `storage-probe-test` and `storage-write-test` features for `nova-kernel` on
  `x86_64-unknown-none`, each with `-D warnings`.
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
  local diagnostics/evidence. The passing eight-test suite writes one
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
The full suite has eight sequential tests:

| Test | Image / inputs | Purpose |
| --- | --- | --- |
| `normal` | Production ISO; no disk | Full production boot through startup overlay and neutral session; supervisor queries the storage service and reports its real state (no device) without launching the probe. Verifies PS/2 mouse events/cursor, no automatic Terminal, explicit Ctrl+Alt+T Terminal launch, Terminal checks, Ctrl+Alt+Q close and neutral-session return |
| `storage_probe` | Temporary diagnostic ISO (`storage-probe-test`); disposable eight-partition FAT disk (five mounted, two unrecognized, one slot-limit) | Exercises the ring-3 storage probe's volume, directory, read, partition-state and negative IPC/FAT checks |
| `storage_write` | Temporary diagnostic ISO (`storage-write-test`); disposable writable FAT32 + NovaFS disk, then a fresh disposable disk under `blkdebug` flush-fault injection | Exercises streaming writes, flushes, failed flush, global flush continuation, unmount after writes, forced dirty-unmount refusal, stale handles, tombstone enumeration, runtime identity authorization (calls 48-51, revocation, dead-owner handle reaping) and reboot persistence across three boots |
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
disposable five-partition disk fixture (two unrecognized payload partitions and
FAT12/FAT16/FAT32 volumes), and boots it. The diagnostic supervisor starts the
storage service, transfers its endpoint capability to the probe and waits for
exit 0. The probe covers the read-only volume operations plus full volume
records, per-volume flush, clean unmount, busy refusal without force,
forced-unmount handle invalidation, zeroed volume-slot tombstones,
`STATUS_NO_DEVICE` on unmounted slots and paged partition enumeration. The
harness requires the probe summary `volumes=5 dirs=4 reads=10 negative=30`, the
line `[IPC] Storage probe partitions=8 mounted=5 unrecognized=2 slot_limit=1`,
the passed marker, clean supervisor and probe termination, and an unchanged
disposable disk hash. Production builds contain no probe path or probe strings; normal
boot starts no probe.

### Storage-write diagnostic test

The `storage_write` diagnostic test compiles the kernel with the
`storage-write-test` feature and boots a temporary single-entry image with a
disposable 52 MiB GPT disk holding a writable FAT32 volume (partition
2048..68628, with mirror FATs and a seeded `/SEED.TXT`) and a bounded NovaFS
volume (partition 69632..102399, 4,096 4 KiB blocks). The probe runs as an
ordinary ring-3 process with one endpoint capability. The harness performs
three QEMU/OVMF boots:

1. Boot 1 streams 36,512 bytes to `/write.dat` on each volume in 4 KiB chunks
   (73,024 bytes total), appends, reads back and verifies every byte, checks
   path/name limit negatives (65-byte component, 17 components), truncated and
   reserved-bit protocol negatives, padded enumeration rejection, busy unmount
   refusal while a writable handle is open, per-volume flush, global flush,
   forced unmount of volume 0 with stale-handle checks, clean unmount of
   volume 1 and tombstone enumeration (`mounted=0 unmounted=2 appended=3`). It
   creates a 70-entry FAT32 root and lists 71 entries (including one created
   between pages) across the four-entry reply limit, fills a 16-entry NovaFS
   directory and creates its last entry between pages, and rejects replayed,
   forged, foreign-handle, closed-handle, replayed legacy-cookie and
   `max_entries == 0` requests; legacy `LIST_DIR` also paginates successfully. It
   checks live read-write partition states before unmount, enumerates all six
   partitions by opcode 23 (`enumerate partitions=6 total=6`, covering
   unmounted, unrecognized, disabled, mount-failed and corrupt-NovaFS damaged
   states with zeroed padding), verifies opcode 22 appends three non-slot
   entries, and queries opcode 25 for measured stack, table, cache and peak
   usage (`[STORAGE-WRITE] STATS ...`). It must print
   `[STORAGE-WRITE] PASS volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2
   faults=0 negatives=22`; the disposable disk must change. A separate identity
   suite on the same boot uses the kernel-delivered principal through
   `SYS_IPC_RECEIVE_IDENTITY`, syscall 49 bind/revoke and syscall 51 liveness
   verification; it checks System, standard-user and administrator access,
   grants and denials, role-`None` revocation and rebind, System-only and stale
   verify results, malformed/stale records and dead-owner handle reaping from a
   cleanup fixture. Its line ends `negatives=38 principal_revoke=pass`, and the
   harness requires `[STORAGE] reaped dead owner handles: 1` plus a clean
   unmount of the cleanup volume.
2. Boot 2 runs on the same disk, verifies both files by stat and byte-for-byte
   readback, prints `[STORAGE-WRITE] REBOOT volumes=2 files=2 bytes=73024`,
   reports the same two nonzero volume IDs as boot 1 and leaves the disk hash
   unchanged.
3. The fault boot uses a fresh disk with a `blkdebug` configuration that
   injects `EIO` on `flush_to_os`. It requires
   `[STORAGE-WRITE] FAULT retained=2 mounted=2 dirty=2` and
   `[STORAGE-WRITE] FAULT volumes=2 failed_mutations=2 failed_flushes=4
   refused_unmounts=3 negatives=10`, both
   `[STORAGE] global flush volume 0 status 18` followed by volume 1, both
   `[STORAGE] unmount refused dirty volume 0/1 status 18` logs, retained
   mounts/handles and the seeded file contents unchanged.

The harness requires the Limine kernel path, the diagnostic probe clean-exit
marker, the continuation/partition/statistics checks on boot 1 and absence of
probe/service/supervisor failure markers on every boot. Production builds
contain no storage-write probe path or strings, and the diagnostic image and
disks are removed after the test.

### Storage crash-consistency host tests

The `nova-filesystem` unit tests add exhaustive in-process fault sweeps for
FAT32 (`fat_write::tests::interrupted_mutations_remount_and_preserve_unrelated_fat32_data`)
and NovaFS (`novafs::tests::interrupted_mutations_recover_previous_or_complete_novafs_state`).
Each sweep fails every individual write call and every flush call for create,
long-name create, mkdir, extend, rewrite, truncate, delete, rename and
flush/`fsync`, remounts a fresh filesystem on the resulting device image and
checks the guarantees documented in `STORAGE-ARCHITECTURE.md` section 8.2:
FAT32 remounts and preserves an unrelated canary file and directory (without
claiming journaling or repair); NovaFS recovers the previous or complete new
generation and passes `verify` and `fsck` with the canary intact. They use host
fault-injecting block devices, not physical disks or torn-sector simulation.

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
eight QEMU tests sequentially, building temporary diagnostic images outside
the repository for the five diagnostic tests.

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
- Volume identity stability, duplicate identifiers, cloned images, malformed
  identifiers and collision handling.
- Bounded paths/components/joins, cache/static-table budgets, mounted and
  unmounted volume enumeration, and handle-generation safety.
- Writable FAT32/NovaFS streaming, flush success/failure, global flush
  continuation, forced dirty-unmount refusal, reboot persistence on disposable
  QEMU disks, paged large-directory continuation with stale/forged/cross-handle
  token rejection, partition-state enumeration including unsupported
  partitions, and measured storage resource statistics.
- Host fault-injection sweeps for FAT32 and NovaFS write/flush boundaries;
  FAT32 remains non-journaled and has no fsck/repair tool.
- Runtime per-user storage authorization, principal bind/revoke and
  dead-owner handle reaping are implemented and covered by host tests and the
  `storage_write` identity suite. Remaining limits: reaping runs at request
  dispatch, not as an asynchronous exit callback; accounts has one active
  session controller; there is no OS-wide application login gate or per-user
  quota; the legacy `VOLUMES` reply keeps its fixed slot count with hidden
  zeroed entries.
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
