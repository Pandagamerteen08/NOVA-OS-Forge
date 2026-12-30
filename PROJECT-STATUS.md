# NOVA OS Project Status

**Status date:** 2026-12-30
**Latest status (2026-12-30 acceptance harness hardening, logging shutdown wait and install rerun):** The host-side acceptance harness `core/runtime_acceptance.py` now waits for the flushed session runtime-log record on the live FAT disk image instead of stopping QEMU after a fixed sleep, fails fast with the QEMU exit code and diagnostics when QEMU exits before required markers, and writes `install-failure-report.txt` (phase, error, serial tail, QEMU diagnostics and target-disk inspection) before install cleanup. `core/test_runtime_acceptance.py` adds 11 passing host tests; the full Python suite passed with 185 tests (1 skipped), and `python core/cli.py verify` and `links` passed. Local `python core/cli.py build` is **NOT RUN** for this host-side harness change because a local build would replace the candidate ISO; CI runs it on the pushed commit. On candidate `8318696b4843eb1f13d588b0268ac3db11f269547bcdba05131ce2767abd49b8` (built from `99c7d39`, unchanged) the `logging` scenario passed with the disk-backed wait (final rerun `acceptance-8318696b-logging-shutdown-fix-final.log`), `install` passed a clean rerun alone (`ok: true`, every check `PASS`, `iso_sha256` matches, 09:06-09:54), and `python core/cli.py boot-test --all` passed all eight tests at the default 180 s timeout when run alone. The boot rerun rewrote `build/testing/nova-os-uefi-candidate.validation.json` with `source_commit: 3875e1e` and `source_dirty: true` (harness/documentation edits were uncommitted) and all eight tests `passed`; the manifest still names `99c7d39` with `source_dirty: false`. The candidate is **unpromoted**; physical hardware is **NOT RUN**; the pre-desktop gate remains unmet (FS-2 exFAT runtime/mount, NTFS/ext, D-144 VirtIO block/AHCI/NVMe/USB mass storage, package install/remove/update/rollback transactions, separately bootable recovery environment, production signing-key separation and revocation, accessibility/localization). Synchronous IPC clients outside the runtime-log and registry paths still treat `STATUS_BUSY` as a plain error. CI for the harness/documentation commit is checked after push.
**Prior status (2026-12-30 runtime logging STATUS_BUSY follow-up, superseded by the latest record above):** Commit `99c7d39` completes the runtime-logging concurrency fix started in `de50572`. The first-run setup service now retries `STATUS_BUSY` for its registry lookup and runtime-log call through `nova_syscall::ipc_call_retry_busy`, and the setup and Terminal early log-endpoint resolution loops retry up to 64 times. The earlier commit added the bounded `STATUS_BUSY` retry (200 yields; other statuses never retried) in the shared application client, Terminal, the supervisor and the service logging helper, with `nova-syscall` host tests and the deterministic `storage_write` markers `queued ipc call-busy=pass` and `queued ipc call-retry=pass`. The clean candidate `build/testing/nova-os-uefi-candidate.iso` is 21,975,040 bytes, SHA-256 `8318696b4843eb1f13d588b0268ac3db11f269547bcdba05131ce2767abd49b8`, built from commit `99c7d397d2bca9c170b180f435f374c49924b4f3` with `source_dirty: false`; manifest and checksum agreed at that time, and the validation record was later rewritten by the default-timeout rerun (see latest status) with all eight boot tests `passed`. It passed all eight boot tests with `--timeout 300` (`NOVA BOOT SUITE PASSED`, exit 0); three local default-180 s runs failed only `storage_write` boot1 by timeout, a standalone `storage_write` test passed twice, and the GitHub Actions QEMU jobs passed at the default timeout. Runtime acceptance on this exact ISO: `ui` three consecutive runs, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio` and `network` PASS; `boot-switch` passed a clean rerun after a load-induced kernel tick self-test failure; `logging` passed a clean rerun after one harness-timing failure; `install` did **not** complete (timeout waiting for installer write markers; serial stopped at `[INSTALLER] write started`; exit 1) and is recorded as **FAIL** on this candidate. Host checks on `99c7d39` passed: 2,093 workspace tests across 70 test suites, formatting, host/freestanding and all five kernel-feature Clippy configurations, 174 Python tests (1 skipped), `nova verify`, `nova links` and the candidate build. GitHub Actions run `52640324583` succeeded in five jobs; the macOS host job was cancelled and is not a pass. A follow-up audit found the setup and early-resolution gaps (fixed in `99c7d39`), stale documentation (fixed), storage-limit violations (cleaned) and residual non-log IPC callers that still treat `STATUS_BUSY` as a plain error. Physical hardware is **NOT RUN**; the candidate stays **unpromoted**; the pre-desktop gate remains unmet (FS-2/exFAT runtime, NTFS/ext, D-144 storage drivers, package transactions, accessibility/localization, separate recovery environment, production key separation). Details are in [CHANGELOG.md](CHANGELOG.md).
**Prior status (2026-12-29 runtime logging STATUS_BUSY fix, superseded by the latest record above):** Commit `de50572` fixes the intermittent missing first application runtime-log record. The logging and registry endpoints accept one pending sender at a time; a concurrent call returns `STATUS_BUSY` without delivery, and the clients treated it as a lost record. `nova_syscall::ipc_call_retry_busy` now retries only `STATUS_BUSY` with a bounded yield loop (200 attempts) and is used by the shared application client, Terminal, the supervisor and the service logging helper; other statuses are never retried so a delivered message cannot be duplicated. Host tests in `nova-syscall` cover the policy and loop, and the `storage_write` boot fixture now requires `[STORAGE-WRITE] queued ipc call-busy=pass` and `[STORAGE-WRITE] queued ipc call-retry=pass`. The clean candidate `build/testing/nova-os-uefi-candidate.iso` is 21,975,040 bytes, SHA-256 `34e8ef39344a4d5a6bca19ca585478fd7b2258b0a097aaf4546fb8678f1cbe1e`, built from commit `de5057218c1c374efd104361e0887e9d661db9c2` with `source_dirty: false`; manifest, checksum and validation record agree. It passed all eight boot tests (`boot-suite-de50572.log`, exit 0) and runtime acceptance on this exact ISO: `ui` three consecutive runs PASS plus `logging`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network` and `boot-switch` PASS; `install` PASS (`ok: true`, every check PASS, iso_sha256 matches; started 17:41, completed 18:36). Logs are under `D:/Nova OS logs/ui-logging-fix-20261229/`. Host checks on `de50572` passed: 2,093 workspace tests across 70 test suites, formatting, host/freestanding and all five kernel-feature Clippy configurations, 174 Python tests (1 skipped), `nova verify` and `nova links`. GitHub Actions run `52619506721` succeeded in five jobs; the macOS host job was cancelled and is not a pass. Physical hardware is **NOT RUN**; the candidate stays **unpromoted**; the pre-desktop gate remains unmet (FS-2/exFAT runtime, NTFS/ext, D-144 storage drivers, package transactions, accessibility/localization, separate recovery environment, production key separation).
**Prior status (2026-12-27 I-1 closure follow-up, pushed to main and CI-verified):** Commit `07e4c1b` closes I-1: queued IPC messages carry the sender's current authority (delivery-time principal resolution plus queued handle-transfer revalidation, with host tests and a QEMU `storage_write` queued-IPC fixture) and extracts the host-tested `DiscoveryRetry` policy (five tests). The clean candidate `build/testing/nova-os-uefi-candidate.iso` is 21,901,312 bytes, SHA-256 `bebbec0cf5f0c0f7ed0ac336633591f33c4ea3dcc9d466c65bc0ee34a7f57069`, built from commit `07e4c1b067cbe402ae559eec66479deef3d2e8bc` with `source_dirty: false`; manifest and checksum agree; the prior candidate `76b390a2...` is preserved as `nova-os-uefi-previous.iso`. It passed all eight boot tests at the default 180 s timeout (`boot-suite.log`, exit 0; the validation record names the clean source commit but flags `source_dirty: true` because two documentation files were uncommitted when the suite ran). Runtime acceptance on this ISO is recorded in `D:/Nova OS logs/ipc-i1-20261227/runtime-summary.txt` (started after the boot suite; not complete at the time of this record). Host checks on `07e4c1b` passed: 2,076 workspace tests across 70 suites (`nova-security` 54, `nova-service-manager` 55), 11 devtools tests, 174 Python tests (1 skipped), formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify`, `nova links`, 32 badges, Markdown lint (125 files) and `git diff --check`; logs under `D:/Nova OS logs/ipc-i1-20261227/verify/`. GitHub Actions run `52184613560` for `07e4c1b` completed with success in all six jobs. One read-only audit found no Critical or High finding; its residuals are recorded in the changelog. Physical hardware is **NOT RUN** and the candidate stays **unpromoted**; the pre-desktop gate remains unmet (FS-2/exFAT, D-144 storage drivers, package transactions, accessibility/localization, separate recovery environment, production key separation).
**Prior status (2026-12-27 earlier final validation record for `0cd8bad`; superseded by the latest record above):** Commits `bcee31b`, `5f0319a`, `a4e6d0e` and `0cd8bad` are pushed to `origin/main`; they fix FS-1 L-9 and I-2, add the storage-discovery startup retry and record the validation. The final clean candidate `build/testing/nova-os-uefi-candidate.iso` is 21,870,592 bytes, SHA-256 `76b390a220a7284ed65c59c827c7a0275852644031181f3579937250d715318e`, built from commit `0cd8badf0967a80aa97c3ed6ab19f6ba3bbf6c62` with `source_dirty: false`; manifest, checksum and `build/testing/nova-os-uefi-candidate.validation.json` agree. It passed all eight boot tests at the default 180 s timeout (`boot-suite-final-76b390a2.log`; validation record all eight `passed`) and all eleven runtime acceptance scenarios (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`; all exit 0; `install` `ok: true`, all checks `PASS`, `iso_sha256` matches, run alone; logs `acceptance-76b390a2-*.log` under `D:/Nova OS logs/final-evidence-predesktop-20261227`). The earlier clean candidate `008f84a4fd685c9a65b7b3ebf564d12da65a4399ecec5f02672805cbf41d194f` (commit `a4e6d0e`, `source_dirty: false`) is preserved as `build/testing/nova-os-uefi-previous.iso` with its validation record; it also passed all eight boot tests (after a first attempt's `storage_write` boot1 hit the 180 s timeout under host load) and all eleven runtime scenarios. Host validation on the same code (source `a4e6d0e`; `0cd8bad` is documentation-only and the later commits change only `assets/badges/`) passed: 2,068 workspace tests across 70 suites, 11 devtools tests, 174 Python tests (1 skipped), formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify`, `nova links`, 32 badges, Markdown lint (125 files) and `git diff --check`. GitHub Actions run `52147126646` for `0cd8bad` passed all six jobs: Host checks (ubuntu-latest, macos-latest, windows-latest), Consolidated QEMU boot validation (Windows, Linux) and FreeBSD tooling check. The later badge-only `[skip ci]` commits `6ef40f2`, `e405916` and `7523f19` touch only `assets/badges/data.json` and `assets/badges/generated/repo-last-commit.svg`; badge workflow runs `52147176727` and `52147978035` succeeded (run `52147131029` was cancelled). A single read-only independent audit found no open Critical or High finding; Medium documentation findings were applied and the Low/Medium retry-bound test gap is recorded below. Open items: queued-IPC revocation window (I-1), deterministic retry-bound test, README static-badge alt text, pull-request template wording, and the gaps below. This final documentation follow-up is CI-tracked in GitHub Actions. The candidate is **unpromoted**; physical hardware is **NOT RUN**; **the pre-desktop gate remains unmet** (FS-2/exFAT, D-144 VirtIO block/AHCI/NVMe/USB mass storage, package transactions, accessibility/TTS, localization, separately bootable recovery, production signing-key separation, queued-IPC revocation); Desktop Interview Section A has not started.
**Prior status (2026-12-27, first validation record; superseded by the final record above):** Local `main` adds three commits on top of `d3ff785`: `bcee31b` (L-9: explicit close of the last `IdentityAuthority` handle revokes all live `User` principals; I-2: the service-manager closes all transferred registry handles on every exit path; documentation consolidation), `5f0319a` (remaining I-2 exit paths and status corrections) and `a4e6d0e` (bounded retry of transient storage discovery in `find_writable_volume`). Clean candidate `build/testing/nova-os-uefi-candidate.iso` is 21,870,592 bytes, SHA-256 `008f84a4fd685c9a65b7b3ebf564d12da65a4399ecec5f02672805cbf41d194f`, built from `a4e6d0ec5dc5fb0a2c0ab6ac85a6f0da85317cae` with `source_dirty: false`; manifest, checksum and validation record agree. It passed all eight boot tests (`storage_write` boot1 first hit the 180 s timeout under host load; the clean rerun passed 8/8 at the default 180 s timeout) and all eleven runtime acceptance scenarios (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`; all exit 0; `install` `ok: true` with all checks `PASS`; host validation overlapped only the final minutes of the `install` read-back phase). Final host checks passed: 2,068 workspace tests across 70 suites, 11 devtools tests, 174 Python tests (1 skipped), formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify`, `nova links`, 32 badges, Markdown lint (125 files) and `git diff --check`; logs are under `D:/Nova OS logs/final-evidence-predesktop-20261227` (`boot-suite-final-008f84a4-rerun.log`, `acceptance-final-*.log`, `host-final-008f84a4/`). A single read-only independent audit found no open Critical or High finding; its Medium documentation findings are applied in the following documentation commit, and the Low/Medium gap (no deterministic unit test for the new retry bounds) is recorded below. Open items: queued-IPC revocation window (I-1: an already queued in-flight message keeps its send-time identity and is not re-authorized at delivery), deterministic retry-bound test, README static-badge alt text and pull-request template wording. At that record the local commits were not yet CI-verified; GitHub Actions run `52147126646` for `0cd8bad` later passed all six jobs. The candidate is **unpromoted** and physical hardware remains **NOT RUN**. **The pre-desktop gate remains unmet** (FS-2/exFAT, D-144 VirtIO block/AHCI/NVMe/USB mass storage, package transactions, accessibility/TTS, localization, separately bootable recovery, production signing-key separation, queued-IPC revocation); Desktop Interview Section A has not started.
**Prior status (2026-12-26, FS-1 pre-commit review, candidate rebuild and commit; CI run for the pushed commit tracked separately):** Six independent read-only reviewers reviewed the whole uncommitted FS-1 change set. Confirmed findings were fixed: Medium M-C (`PrincipalTable::bind_user` rebinding now lowers every other live `User` principal of the target's previous session generation, with host test `rebinding_a_user_parent_lowers_previous_generation_children`), High H-1 (boot harness default timeout raised from 90 s to 180 s in `core/test_boot.py` and `scripts/windows/Test-NOVA.ps1` so the CI boot jobs do not time out in `storage_write`), Low L-5 (`write_denial_status` keeps the precise refusal or mode status for a read-only grant on a volume that cannot accept writes), Low L-7 (documentation drift), and Low L-8 (`core/runtime_logs.py` selects the FAT layout from `BPB_FATSz16`, with new test `test_fat16_extended_boot_parameters_are_not_read_as_fat32_geometry`). Low L-9 (explicit early close of `IdentityAuthority`) is documented as accepted, Informational I-2 (pre-existing service-manager transferred-handle retention) is recorded as a follow-up, and the Low L-6 FAT32 classification trial was reverted because the storage-probe fixture pins `UNSUPPORTED_FEATURE` for a valid FAT32 volume with FAT mirroring disabled (the failed probe run is preserved as `commit-boot-suite-attempt1-reverted-classification.*`). The final candidate ISO `build/testing/nova-os-uefi-candidate.iso` (21,164,032 bytes, SHA-256 `36c4506d798112b308db2111462b8735fdcde509e040f69f26b1ec41d3fd9782`, commit `d51b31d9`, `source_dirty: true`) passed host checks (2,063 workspace tests across 70 test suites — 35 unit-test binaries and 35 doc-test suites, 11 devtools tests, 174 Python tests with 1 skipped), the full eight-test boot suite with the default 180 s timeout (`commit-boot-suite`), and all eleven runtime acceptance scenarios (`commit-acceptance-*`); logs are under `D:\Nova OS logs\final-evidence-identity`. The owner authorization recorded as D-148 covers the single FS-1 commit on `main` and a normal push without promotion. CI for the uncommitted tree is **NOT RUN** and physical hardware is **NOT RUN**; the candidate stays unpromoted. Details are in the canonical [FS-1 acceptance report](documentation/reports/FS-1-ACCEPTANCE-REPORT.md), [EVIDENCE-INDEX.md](documentation/reports/EVIDENCE-INDEX.md) and [CHANGELOG.md](CHANGELOG.md).

**Prior status (2026-12-26, FS-1 owner closeout; documentation-only, uncommitted; superseded by the pre-commit review, rebuild and commit record above):** The owner approved all four FS-1 closeout decisions on 2026-12-26: (1) keep the no-OS-wide login gate and let unauthenticated applications use ordinary, non-security Settings `OP_GET`/`OP_SET`/`OP_STATUS` while security-sensitive operations stay protected; (2) accept the five-slot legacy volume-enumeration limit as a documented Low, with the existing ABI preserved and an additive, versioned interface for any future expansion; (3) accept accounts `OP_STATUS` as an unauthenticated readiness and owner-state probe that discloses no credentials and grants no authorization; (4) correct the protected `tools/README.md` so the boot-test count says eight and `storage_write` follows `storage_probe` in lines 52-54 (applied). The decisions are recorded as D-147 in [documentation/development/NOVA-OS-PROJECT-DECISIONS.md](documentation/development/NOVA-OS-PROJECT-DECISIONS.md) and in the canonical [FS-1 acceptance report](documentation/reports/FS-1-ACCEPTANCE-REPORT.md). This closeout changed documentation only after the candidate build: candidate `build/testing/nova-os-uefi-candidate.iso` (21,166,080 bytes, SHA-256 `fc8ef656967e40135e575f39aaefec82d9445e75fb89896439f64558f4f220c8`, `source_dirty: true`) and its eight boot-test and eleven runtime acceptance results are unchanged, and the candidate is not an exact snapshot of the final working tree. Closeout documentation checks passed. No Critical, High or Medium audit finding is open; CI and physical hardware remain **NOT RUN** and the candidate stays unpromoted.
**Prior status (2026-12-23, FS-1 final independent re-audit and rebuilt acceptance candidate, uncommitted; superseded by the 2026-12-26 owner closeout record above):** The uncommitted tree at `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`) has been rebuilt after the fresh final independent audit fixed Medium M-A (service-manager registry and update/recovery/package/settings now authorize callers from the kernel identity, require System for privileged operations, and limit unauthenticated app resolution to display, logging, settings, package and storage; the Settings app keeps non-security `OP_GET`/`OP_SET` without an OS-wide login gate as an accepted owner decision) and Medium M-B (kernel capability teardown lowers all live `User` principals with `PrincipalTable::revoke_all_users()` when the last `IdentityAuthority` holder exits, and the QEMU cleanup fixture verifies `[IDENTITY] revoked live user principals after authority exit: 1`). Final candidate ISO `build/testing/nova-os-uefi-candidate.iso` is 21,166,080 bytes with SHA-256 `fc8ef656967e40135e575f39aaefec82d9445e75fb89896439f64558f4f220c8`; it passed all eight QEMU/OVMF boot tests, all eleven runtime acceptance scenarios (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`), 2,062 workspace tests across 70 binaries, 11 devtools tests, 173 Python tests (1 skipped), formatting, host/freestanding and five kernel-feature Clippy configurations, `nova verify`, `nova links`, badge check, Markdown lint and `git diff --check`; evidence is under `D:\Nova OS logs\final-evidence-identity` (`reaudit-*`). The canonical record is [documentation/reports/FS-1-ACCEPTANCE-REPORT.md](documentation/reports/FS-1-ACCEPTANCE-REPORT.md). Fixed legacy slot counts, accounts `OP_STATUS` and the remaining product limits are recorded Lows; `tools/README.md` was not edited at that time (the owner approved the correction on 2026-12-26); CI and physical hardware are **NOT RUN** and the candidate is unpromoted.
**Prior status (2026-12-22, FS-1 identity and runtime authorization final acceptance, uncommitted; superseded by the 2026-12-23 final re-audit record above):** The uncommitted tree at `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`) completes the owner-approved FS-1 identity, accounts-caller and storage-authorization work within the existing ABI. Global ABI `0x0410`, `ABI_RECORD_VERSION = 1`, every existing call and all fixed layouts 0-47 are unchanged; 52 calls now exist (0-51). Calls 48-51 are additive: 48 `SYS_IPC_RECEIVE_IDENTITY` (unchanged 48-byte `IpcReceiveRequest`, 136-byte reply = 64-byte `IpcReceiveResponse` + 72-byte `CallerIdentity` with its own `abi_version = 1`), 49 `SYS_IDENTITY_BIND` (72-byte request / 24-byte reply; binds a live User target as Standard or Administrator, or revokes with role `None` and zero account fields to Unauthenticated while keeping PID/instance, cascading that revocation to every other live `User` principal sharing the revoked `session_generation` while independent sessions and `System` stay valid; rejects zombie/dead/stale targets and protects System), 50 `SYS_IDENTITY_INFO` (8-byte request / 80-byte reply, self only) and 51 `SYS_IDENTITY_VERIFY` (24-byte request / 16-byte reply, System-only liveness check that returns only a live bit and never identity fields). The kernel assigns principals (`System` for trusted services/root images, Unauthenticated for raw System/Unauthenticated children, inherited user fields with a fresh instance for bound-User children, parent-derived for signed `.nexe` apps), removes them on teardown and treats PID reuse as a new instance. Built-in user-facing applications (Terminal, Window Test, Files, System Monitor, Package Manager, Help and Settings) launch through the parent-derived application path, not the trusted-service path; under the `ui` scenario Files reports `[FILES] Storage unavailable; showing truthful empty state.` and maps its window normally. The accounts service requires System for `OP_CREATE_OWNER`, refuses to bind System callers or preempt another process's active session on sign-in, requires the exact bound caller for list/password/lock/sign-out, requires the same revoked process instance for unlock and locked sign-out, rebinds with a fresh generation, restores the previous session on bind failure and clears dead bound sessions through `SYS_IDENTITY_VERIFY`; a new host-tested `nova-accounts::authority` policy module covers these rules, and the `storage_write` diagnostic starts the real accounts service through a test-only service-control capability and transferable storage endpoint, reporting `[STORAGE-WRITE] accounts bootstrap=pass negatives=2` and `[STORAGE-WRITE] accounts runtime auth=pass owner=created lock=pass unlock=pass signout=pass negatives=6`. Storage authorizes every sensitive operation from kernel identity with explicit system and per-user grants, no fixed `Credentials(0, 0)` shortcut, no UID 0 bypass, and administrator data grants still required; only System or an authenticated Administrator may unmount, force-unmount, change grants, enumerate partitions, read statistics or issue global flush. Side-channel fixes authenticate every volume-indexed handler before mount-mode, refusal or missing-slot checks, including `write_denial_status`, `MOUNT_GRANT`, `MOUNT_INFO`, `VOLUME_RECORD` and `FLUSH_VOLUME`, so unauthorized callers cannot distinguish slot state; the legacy `VOLUMES` reply and `VOLUME_ENUMERATE` keep fixed slot counts with hidden entries zeroed (documented Low). Before serving requests storage calls `SYS_IDENTITY_VERIFY` for handle owners and reaps handles of dead process instances, releasing mount lifecycle counts and logging `[STORAGE] reaped dead owner handles: N`; this is request-driven, not an asynchronous exit callback. The final testing candidate ISO `build/testing/nova-os-uefi-candidate.iso` is 21,161,984 bytes with SHA-256 `ab8ae041c9788a351a6b0ce67f3e16fa538e0e052538ac1f1a6c17dd9550903d` (`source_dirty: true`, commit `d51b31d9048b677953151c7c81380d4352c66884`) and passed all eight sequential QEMU/OVMF boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) with evidence in `final-boot-suite-2` and `build/testing/nova-os-uefi-candidate.validation.json`. `storage_probe` passed `volumes=5 dirs=4 reads=10 negative=30` with `partitions=8 mounted=5 unrecognized=2 slot_limit=1`. `storage_write` passed standalone and inside the suite across all three boots: boot 1 reported the unchanged legacy streaming summary `volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2 faults=0 negatives=22`, the identity line `auth=pass users=2 revoked=1 stale=rejected foreign=rejected invalid=rejected admin=ok negatives=38 principal_revoke=pass`, the accounts markers above, `[STORAGE] reaped dead owner handles: 1` before the verifier probe and clean unmount, and `[STORAGE-WRITE] STATS stack=51872 stack_limit=81920 samples=11975 static=43568 static_limit=65536 cache=0 open_files=4 open_dirs=2 reply=7200 partitions=6 volumes=2`; boot 2 reported `REBOOT volumes=2 files=2 bytes=73024` with identical volume IDs and an unchanged disk hash; the `blkdebug` fault boot reported `retained=2 mounted=2 dirty=2` and `volumes=2 failed_mutations=2 failed_flushes=4 refused_unmounts=3 negatives=10`, kept both mounts dirty and verified global flush order; logs are `identity-storage-write-final-2.log`, `final-storage-write-2`, `identity-boot-suite-final-2.log` and `final-boot-suite-2`. Host checks passed: 2,061 workspace tests across 70 test binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify` (124 Markdown files), `nova links`, Markdown lint (125 files, including the untracked FS-1 acceptance report) and `git diff --check`, with evidence in `D:\Nova OS logs\final-evidence-identity` (`identity-host-checks-5.log`, exit 0; build `identity-build-final-3.log`, exit 0). Runtime acceptance passed all eleven scenarios on this candidate (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`): `boot-switch` and `install` passed in clean standalone reruns after two earlier `boot-switch` attempts under concurrent installer load failed on a transient `no writable volume` startup timeout (logs kept in `failed-under-load`) and the first `install` attempt was interrupted before completion. The complete installer run reported `ok: true` and `PASS` for installer completion, installed-disk verification and boot, signed setup spawn, disk-backed setup and application launch, first-run setup completion, account and settings persistence and second boot skipping setup, with evidence under `D:\Nova OS logs\final-evidence-identity\final-acceptance\install` and `acceptance-install.log`. Remaining limits: no OS-wide application login gate; user-facing apps run unauthenticated until bound; dead-owner reaping is request-driven; accounts has one active session controller; no per-user disk quota; FAT32 is not journaled. One fresh independent audit pass found no unresolved Critical, High or Medium findings (M1 cascade revocation and M2 accounts runtime coverage were fixed and retested; fixed slot counts in `VOLUMES`/`VOLUME_ENUMERATE` remain a documented Low); see `documentation/reports/FS-1-ACCEPTANCE-REPORT.md`. The work is uncommitted; CI is **NOT RUN** for uncommitted work and physical-hardware validation remains **NOT RUN**. Known-good ISOs are unchanged (`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`, `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676`). Protected `tools/README.md` was not edited at that time; the owner approved the correction on 2026-12-26 and lines 52-54 now list eight tests with `storage_write` after `storage_probe` (D-147).
**Prior status (2026-12-22, pre-identity FS-1 closure record; superseded by the latest identity record above):** The uncommitted tree at `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`) now closes the remaining FS-1 storage gaps within the approved architecture. It adds opcode 23 `PARTITION_ENUMERATE` (bounded pages of every validated partition with distinct discovery, signature hint, recognition, support, metadata, mount, refusal, slot-limit and duplicate-ID states, including unsupported/disabled/failed partitions that remain visible but are never mounted or modified), opcode 24 `LIST_DIR_V2` (four-entry pages with a single-use 64-bit continuation token bound to a live directory handle and generation; replay, forgery, foreign-handle, closed-handle and legacy-cookie cases are rejected), and opcode 25 `STORAGE_STATS` (measured stack, table, cache and peak counters). Directory enumeration now streams from paged FAT32 and NovaFS backends into the bounded reply, removing the 64-entry/5,120 B static directory cache (cache limit 0 B) and supporting directories larger than 64 entries without holding them in memory. Discovery keeps partition outcomes separate from mount success, and the storage service stack was raised from 16 to 20 pages after the 2026-12-22 probe measured a 51,600 B sampled stack high-water (13.9 KiB margin at 16 pages). Host fault-injection sweeps interrupt every write and flush call for FAT32 create, long-name create, mkdir, extend, rewrite, truncate, delete, rename and flush and for NovaFS create, mkdir, extend, rewrite, 10 KB write, truncate, delete, rename and `fsync`; FAT32 is explicitly not journaled and has no fsck/repair, while NovaFS recovers the previous or complete new generation and passes `verify`/`fsck`. The storage protocol audit added compile-time record-size/layout assertions and tests for opcodes 1-25. The final testing candidate ISO `177465fd748c7c5bd3c342ba296d7a2674281a59f33265d4713abc1c1434544e` (20,987,904 bytes, `source_dirty: true`) passed all eight sequential QEMU/OVMF boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`); `storage_probe` passed `volumes=5 dirs=4 reads=10 negative=30` with eight partitions (five mounted read-only FAT volumes, two unrecognized, one slot-limit FAT12), and `storage_write` passed all three boots with `negatives=22`, paged 71-entry FAT32 and 16-entry NovaFS directories (including legacy `LIST_DIR` pagination and `max_entries == 0` negatives), live read-write and post-unmount partition states (six partitions; unmounted, unrecognized, disabled, mount-failed and corrupt-NovaFS damaged), opcode-22 appending of three non-slot entries, `STORAGE_STATS` (stack 51,600 B of 81,920 B, 10,581 samples, static tables 42,128 B of 65,536 B, cache 0 B, open-file/dir peaks 2/2, largest reply 7,200 B), reboot persistence and the `blkdebug` flush-fault run. Host checks passed: 2,031 workspace tests across 70 test binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify` (124 Markdown files), `nova links`, Markdown lint (124 files) and `git diff --check`. Runtime acceptance passed all eleven scenarios on this candidate (`logging`, `ui`, `update`, `recovery`, `boot-switch`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `install`, each exit 0, logs under `D:\Nova OS logs\acceptance-auditfix`); `install` reported `ok: true` and `PASS` for `installer_completed`, `installed_disk_verified`, `installed_disk_boot`, `signed_setup_spawn`, `disk_backed_setup`, `disk_backed_application`, `first_run_setup_complete`, `account_persisted`, `settings_persisted` and `second_boot_skips_setup` against ISO SHA-256 `177465fd748c7c5bd3c342ba296d7a2674281a59f33265d4713abc1c1434544e`. Per-user authorization remains **NOT IMPLEMENTED** at runtime: the kernel-managed principal plus additive identity-bearing receive-syscall design is documented and awaits owner approval, so the storage security boundary is not claimed complete. FAT32 crash consistency is limited as documented. The work remains uncommitted for owner review; CI cannot test uncommitted work without push, and physical-hardware validation remains **NOT RUN**. Measured final debug `storage_service.elf`: 239,364 B loaded sections (`.text` 178,292 B, `.rodata` 18,496 B, `.data` 5,712 B, `.bss` 36,864 B), 60 image pages including alignment (245,760 B) plus a 20-page (81,920 B) stack, upper bound 80 pages (327,680 B); no heap.
**Prior status (2026-12-21, FS-1 storage foundation completion):** FS-1 completion work is implemented on the uncommitted tree at `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`). The working tree adds the writable FAT32 and NovaFS `storage_write` diagnostic (three boots: write/verify/flush/busy-refusal/force-unmount/stale handles/tombstone enumeration, reboot persistence with identical volume IDs, and a `blkdebug` flush-fault boot that keeps dirty mounts intact and refuses forced unmount), extends the read-only `storage_probe` checks to `volumes=3 dirs=4 reads=10 negative=30`, audits volume identity derivation and rejects duplicate IDs fail-closed, adds the additive `VOLUME_ENUMERATE` opcode (22) with a full opcode/record layout audit, enforces bounded paths, streaming large-file I/O, compile-time cache budgets and dirty-tracking with forced-unmount refusal, and records design-only authenticated caller identity and installer partition-protocol sections (no established ABI changed). The testing candidate ISO `9aa28038bd081b8be47d9f939e6143d9093824ffe06a033ef8f508882d259e5f` (21,626,880 bytes, `source_dirty: true`) passed all eight sequential QEMU/OVMF boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`). Host checks passed: 2,024 workspace tests, 173 Python tooling tests (1 skipped), formatting, host/freestanding and five kernel-feature Clippy configurations, `nova verify`, `nova links`, Markdown lint (124 files) and `git diff --check`. The work is uncommitted for owner review; devtools tests, runtime acceptance scenarios, CI and physical-hardware validation were not re-run or remain **NOT RUN** for this change set. Per-user permission enforcement remains **NOT IMPLEMENTED** at runtime, and the additive caller-identity ABI proposal needs owner approval. Measured debug `storage_service.elf` memory: 233,340 B loaded sections (59 image pages including alignment) plus a 16-page (65,536 B) stack, upper bound 75 pages (307,200 B); static table budget 42,512 B of 65,536 B and directory cache 5,120 B of 8,192 B; no heap.
**Prior status (2026-12-20, A/B boot-entry and kernel switching update; superseded by the 2026-12-21 FS-1 record above):** Real Limine A/B boot-entry and kernel switching with service-level rollback is implemented and verified in QEMU/OVMF. The clean candidate ISO `f78e70ae060546ca9ddfb80baca091eaa5581e06955d119d69afa8d6f66d98f8` (21,544,960 bytes) built from commit `8663b9de091dcc6a604076da7137a055928c11d2` (`source_dirty: false`) passed the seven-test QEMU/OVMF boot suite and the `update`, `recovery`, `boot-switch` and `install` runtime acceptance scenarios on the same ISO. CI run `50689112789` for `8663b9d` passed all six jobs. Installed systems receive a generated two-entry Limine configuration on the ESP (`/NOVA OS` → `/boot/limine/nova-kernel`, `/NOVA OS Slot B` → `/boot/limine/nova-kernel-b`) plus both kernel files; the production ISO keeps its single-entry configuration. On update staging the update service switches `default_entry` to the candidate slot after staged files verify (failing closed on a missing, invalid or unwritable configuration), keeps the candidate entry after a healthy boot, and restores the previous entry on rollback; recovery keeps the entry aligned with the repaired or restored slot. The kernel detects the booted slot from the Limine executable-file request (`[BOOT] Kernel image: <path>`, `[BOOT] Boot slot: A|B`) and prefers `/slots/a` or `/slots/b` for disk-backed `.nexe` loads. The new disk-only `boot-switch` scenario confirms stage switches the entry to slot B, the next boot loads `/boot/limine/nova-kernel-b` and reports `[BOOT] Boot slot: B`, healthy and idle boots keep slot B, candidate failure leads to rollback restoring `default_entry: 1`, and the next boot loads `/boot/limine/nova-kernel` with `[BOOT] Boot slot: A`; user data is preserved and the exact configuration bytes are checked on disk after every boot. The `update` and `recovery` scenarios assert the B/A configurations and `[UPDATE] boot-entry default=...` / `[RECOVERY] boot-entry default=A` markers, and `update` confirms that an invalid `default_entry: 7` configuration fails closed during staging (error result, no activation, staged file removed, markers and configuration unchanged); `install` wrote and verified 40 payload files including the generated A/B configuration and slot B kernel copy (its write and verification now take about 45 minutes under software emulation because both kernel copies are written through emulated ATA PIO; the scenario wait limit was raised to 75 minutes) and booted the installed disk via the slot A kernel. The other runtime scenarios (`logging`, `ui`, `usb`, `window`, `audio`, `network`, `disk-nexe`) were not re-run for this change set and were last verified on candidate `b2afb121638e6de3ad7c8bc3a7392f2db0600bd4a1f26efee9939ce6f523ef1c`. Limine 12.11.3 has no boot-attempt counter or fallback entry, so a candidate kernel that fails before the update service runs still needs the boot menu or recovery to select the previous slot; service-level failure detection and health rollback work automatically. Both installed kernel files are copies of the source ISO kernel, and update bundles stage only files under `/slots/<slot>` (8 files, 16 KiB pool), so delivering a different kernel image through updates is not implemented yet; slot-preferred `.nexe` lookup under `/slots/<slot>` is implemented but not yet exercised by a runtime scenario. The owner confirmed keeping `KERNEL-V1-READINESS.md`, `LINKER-BUILD-K4-GRAPHICS-VALIDATION-REPORT.md` and `PHASE-3-CLOSEOUT.md` (D-118); the installed A/B entry decision is D-120. Local checks passed: formatting, 2,012 workspace tests, 11 devtools tests, 173 Python tooling tests (1 skipped), host/freestanding and four kernel-feature Clippy configurations, `nova verify`, `nova links`, badge check and Markdown lint (121 files). Physical hardware and audible playback remain **NOT RUN**; the pre-desktop milestone remains incomplete.
**Prior status (2026-12-20, pre-desktop validation update; superseded by the A/B boot-entry update above):** The clean candidate ISO `b2afb121638e6de3ad7c8bc3a7392f2db0600bd4a1f26efee9939ce6f523ef1c` (21,483,520 bytes) built from commit `6acd7ba968802f7dd870ec75d8c9c26bd9dbbcfd` (`source_dirty: false`) passes the seven-test QEMU/OVMF boot suite and all ten runtime acceptance scenarios, with no `[RUNTIME-LOG] persistence failed` or `failed component=` markers in the run logs except the documented installer ISO boot memory-only status 23 fallback (the installer ISO has no writable system volume until the installer formats the target; no other persistence failure is allowed). QEMU/OVMF runtime acceptance against the signed `.nexe` testing candidate passes: `usb` (xHCI keyboard and mouse attach, key presses, pointer events, disconnect and re-attach), `window` (two simultaneous compositor windows, committed initial frames, focus gained/lost, key and pointer events routed to both windows, clean close and return to the neutral session), `ui` (Terminal, Files, Help, System Monitor, Package Manager and Settings launch/close with per-component runtime logs; Settings changes verbosity to Debug and persists it across reboot), `logging` (four boots writing `/system/runtime-logs/<component>/runtime.log` records, rotation keeping only `.1`–`.3`, reboot persistence and mirroring into the in-repository `runtime-logs/` tree), `recovery` (corrupt boot metadata repaired from `/system/recovery/request` with user data preserved and a healthy next boot), `audio` (Intel HDA ready, startup chime off by default and `frames=480000` playback when `/system/startup-sound` is enabled), `update` (metadata and file-staging state machine only: healthy slot-B staging, candidate-failure rollback to slot A and interrupted-staging retry with user data preserved; the bundle is checked by SHA-256 only, limited to 8 files x 16 KiB, and no real Limine boot-entry or kernel switch occurs) and `network` (VirtIO-net link, DHCP lease, ARP and ICMP reply, UDP echo received and TCP echo matched against the host echo peers, DNS resolution of `example.com` through the DHCP DNS server, then service ready; IPv6 is not implemented at runtime, and the DNS lookup depends on QEMU user-mode networking and a working host resolver), `install` (native installer keyboard target selection and typed `INSTALL` confirmation; 39 payload files written and read back verified on the ESP, SystemA and SystemB (the installer also wrote the GPT and formatted ESP, Recovery and Data); host GPT/ESP check; the installed target disk boots alone under OVMF; signed disk-backed `setup.nexe` and the disk-backed Help application are verified from the installed disk; keyboard-driven first-run setup creates the owner account and persists `/system/setup-complete`, `/system/settings.bin` and `/system/accounts.bin`; a second boot skips setup) and `disk-nexe` (signed Help `.nexe` on FAT32 verified and launched from disk; a tampered copy is rejected with a hash mismatch, not launched and not replaced by the embedded copy). The legacy ATA driver uses time-based IDENTIFY (5 s), PIO (10 s) and CACHE FLUSH (15 s) timeouts derived from the TSC, which removes the storage-busy failures that previously broke UI runtime-log persistence. The service manager starts nine boot services in validated dependency order (`[SVC-MGR] policy graph validated services=10 boot=9`) with bounded restart, and display starts on demand. The device catalog reports only legacy-IDE ATA as a validated storage driver; AHCI, NVMe and other mass-storage controllers are reported as unsupported. The development signing root was rotated after the previous development-only key was removed during log cleanup: the new external key is at `D:/Nova OS logs/nova-dev-keys/nova-dev-root.key` (key_id `1894866988`), the embedded development anchor and tests are updated, the GitHub Actions secret `NOVA_DEV_SIGNING_KEY` is updated; production keys and preserved known-good ISOs are unchanged. Recovery is a normal-boot service that consumes `/system/recovery/request`; a separate recovery boot mode is not implemented. Signed `.nexe` handling is verified on two paths: the kernel verifies embedded signed containers (Ed25519 signature, purpose, payload hash, metadata), and for `setup.nexe`, `installer.nexe` and the six applications it first loads the signed file from the installed FAT32 partition through the same embedded development trust root and checks. An absent file, or a disk/GPT/FAT volume that cannot be read or mounted, uses the embedded signed copy; a file present at the expected path that fails size, read or signature/hash verification is rejected fail-closed with no embedded fallback (`disk-nexe` scenario), and the supervisor returns to the neutral session after a failed user application launch. The installer, installed-disk boot and first-run setup are verified in the `install` scenario; the installer supports only legacy-IDE ATA with the target on primary master and the source on primary slave, has no AHCI/NVMe support and no selectable installation profile. First-run setup accepts fixed defaults for the region, display, privacy and audio steps; application selection is not implemented. Package install/remove/rollback, a separately bootable recovery environment, automatic fallback when a candidate kernel fails before the update service runs (Limine has no boot-attempt counter or fallback entry), account login/session gating, accessibility service/TTS/scaling/localization, runtime IPv6/NDP/SLAAC, AHCI/NVMe drivers, production/development key separation, revocation enforcement and installation-profile choices remain **NOT IMPLEMENTED** or **NOT VERIFIED**. Physical hardware and audible playback are **NOT RUN**. All QEMU results are emulator evidence only. The pre-desktop milestone remains incomplete against all fifteen completion criteria. The authoritative ISO identity, clean-state flag and validation record are in `build/testing/nova-os-uefi-candidate.json` and `build/testing/nova-os-uefi-candidate.validation.json`.
**Pre-desktop status (2026-12-18, after owner interview; superseded by the 2026-12-19 record above):** the owner-approved application runtime log layout is recorded under [runtime-logs/README.md](runtime-logs/README.md) and [APPLICATION-RUNTIME-LOGS.md](documentation/development/APPLICATION-RUNTIME-LOGS.md); live ring-3 file logging, rotation, Settings-controlled verbosity and host mirroring are still **NOT IMPLEMENTED**. Signed packaging now puts genuine `.nexe` files in the candidate ISO, including `/startup.nexe` in the ISO root, `/system/setup.nexe`, `/system/installer.nexe`, `/system/apps/org.nova.*.nexe` and matching signed `.npkg` records; the build validates extracted signatures. Positive and tampered/missing runtime `.nexe` spawn tests remain **NOT RUN** (only the negative probe exists). HDA capability reads were corrected to byte-wide registers and PCI decode/bus mastering is enabled; QEMU/OVMF shows `[HW] Audio device bound (Intel HDA)`, `[AUDIO] Ready 48000Hz stereo PCM16` and, with no setting file, the off-by-default chime skipped. With `/system/startup-sound` set to `enabled=1` on a disposable FAT disk, QEMU/OVMF (build before the final clean rebuild, after the audio storage-busy retry fix) logged `[AUDIO] Startup chime played: frames=480000 bytes=1920000` and `[AUDIO] playback complete`; the QEMU WAV backend captured non-zero stereo PCM16 (peak 5497). Audible physical playback is **NOT RUN** and remains unverified on hardware. The supervisor now launches the installer with source/target block capabilities, ATA supports primary master and slave, and FAT streaming uses a cached cluster cursor. QEMU/OVMF installer testing reached `[INSTALLER] started`, target and source detection, `source kernel bytes=12188400`, `skipped unbounded /system entries=1` and `[INSTALLER] confirmed`; full media write, completion, installed-disk boot and persistence remain **NOT VERIFIED** because ATA PIO writing is still too slow for the bounded test run. Update/recovery have host tests only; live runtime update, failure recovery and user-data preservation tests remain **NOT RUN**. xHCI keyboard and mouse enumeration is verified in QEMU, but actual keyboard/pointer delivery through the input service is **NOT RUN**. USB HID disconnect/reconnect is **NOT RUN**. All QEMU results are emulator evidence only; physical hardware is **NOT RUN**, and the pre-desktop milestone is **NOT complete**. The authoritative current ISO identity, clean-state flag and validation record are in `build/testing/nova-os-uefi-candidate.json` and `.validation.json`.
**Pre-desktop runtime integration update (2026-12-18, earlier record; superseded on HDA and installer):** concurrent writable storage startup, first-run setup persistence, the Package reboot stack fix, corrected application linker bases and the shared hardware MMIO page-table window are in place. QEMU/OVMF verified setup through applying and across reboot, six applications, writable FAT32 mounts, DHCP/ARP/ICMP networking, and xHCI USB keyboard plus mouse enumeration. HDA audio still fails at command rings, so audio is unavailable and the off-by-default startup chime stays skipped. Installer runtime, signed `.nexe` spawn, update/recovery end-to-end, physical hardware and audible playback remain **NOT RUN**; the pre-desktop plan is **not complete**.
**Pre-desktop input and neutral-session update (2026-12-18):** PS/2 mouse support, the pointer input syscalls, the software pointer cursor, the neutral session screen and the explicit Terminal launch/close lifecycle are implemented and local QEMU/OVMF-tested. Normal boot now runs the startup overlay, then the neutral session; Terminal is **not** launched automatically. Ctrl+Alt+T requests Terminal launch (the session exits with status `42`), Ctrl+Alt+Q closes Terminal cleanly, and the supervisor restarts the neutral session. The production QEMU normal test verifies seven ordered pointer events (movement, left/right buttons, wheel), the software cursor, the absence of automatic Terminal, explicit Terminal launch and return to a second neutral session. Genuine capture: `media/screenshots/session/neutral-session.png` (QEMU/OVMF only). The wider pre-desktop plan is **not complete**: USB HID/xHCI, general device management, networking runtime, HDA audio runtime, writable storage, signed disk-backed `.nexe` loading, service manager, settings, accounts, installer, first-run setup, updates, recovery, compositor/windowing, pre-desktop applications and full accessibility/localization remain unimplemented at runtime. No desktop shell exists. Final testing candidate metadata is in `build/testing/nova-os-uefi-candidate.json` and its validation record; known-good ISOs are unchanged. Physical hardware and audible audio are **NOT RUN**. USB HID, networking, audio, disk write, installer, setup, update, recovery and graphical-window tests are **NOT RUN**.
**Validated source baseline:** the recorded CI-verified baseline is implementation commit `1e72a6b3ad258b57d6fd98bedd7813b558563260` (GitHub Actions run `49893573628`, all six jobs); later commits have their own tracked runs. **Historical candidate ISO source commit (before stabilization):** `2080ca0e45302996b35405928d58b90e018296da` (scheduler blocking/sleeping milestone, blocked and sleeping descendant cleanup tests and MSI destination APIC fix). At migration on 2026-12-18 the current testing candidate under `build/testing/` was the clean build from commit `606de54701898a11af4f5f0883afc753a04b5429` (`source_dirty: false`, 10,110,976 bytes, SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`); later clean rebuilds replace the testing ISO and its manifest, checksum and validation record together. Earlier baselines `7be787a` (run `49870248564`), `226c515` (run `49840335323`) and the `6bc1900`/`08e70d8` closeout records remain historical.
**Stabilization evidence (2026-12-17 clean build, migration baseline):** the single-production-entry, isolated-diagnostic, startup-optimization and cleanup changes are committed on `main` as `606de54701898a11af4f5f0883afc753a04b5429`. The clean candidate ISO was 10,110,976 bytes, SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04` (`source_dirty: false`), with one `NOVA OS` entry and the normal kernel `/boot/limine/nova-kernel` (5,606,040 bytes, SHA-256 `0b9aa4d5eec6cc6b98e97219a15dffb601f2dfe551595cffb692175451dd2053`). All seven sequential QEMU/OVMF tests passed against this ISO (`normal`, `storage_probe`, `exception`, `page_fault`, `block`, `driver`, `dma`), recorded in `build/testing/nova-os-uefi-candidate.validation.json`. The normal test verified single-entry auto-boot, real no-device storage state reported by the supervisor, zero storage-probe or legacy ATA/storage markers, startup overlay handoff and Terminal checks (at that historical commit Terminal launched automatically; this behavior was replaced on 2026-12-18 by the neutral session and explicit Terminal request); the isolated storage probe passed `volumes=3 dirs=3 reads=10 negative=21`. Local host checks passed: 1,757 workspace tests across 70 test binaries, 138 Python tooling tests, formatting, host/freestanding and all four kernel-feature Clippy configurations, `nova verify`, links, badge check and Markdown lint (119 files). Physical hardware is **NOT RUN**; audible startup audio is **NOT RUN**. CI status for pushed commits is tracked in GitHub Actions and summarized in [EVIDENCE-INDEX.md](documentation/reports/EVIDENCE-INDEX.md). Historical capability-milestone record (2026-12-17): candidate ISO 26,587,136 bytes, SHA-256 `acef814c9f918d64003daef98e7d454121ad847bc3972bb22a6af52a606a2a55`; all six then-defined QEMU/OVMF entries passed against it. Historical evidence state recorded on 2026-12-16: the tree then passed 1,214 workspace tests, 114 Python tooling tests, host/freestanding/block-test/exception-test/page-fault-test and kernel Clippy, freestanding check, formatting, `nova verify`, links, badge check, Markdown lint and `git diff --check`. The six-entry QEMU/OVMF suite passed on 2026-12-16 against the clean candidate ISO built from `2080ca0` (23,678,976 bytes, SHA-256 `f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`), including the 43-check ring-3 security probe, live-owner denial, Terminal exit/fault containment, survivor scheduling, orphan subtree reaping, scheduler blocking and blocked/sleeping descendant cleanup, saved-slot frame containment, FPU/SSE isolation, FAT mount checks and all ten Terminal commands. Physical hardware is **NOT RUN**. The native Terminal is a full-screen persistent ring-3 process with ten built-in commands (`about`, `clear`, `echo`, `help`, `history`, `memory`, `processes`, `system`, `uptime`, `version`), ABI `0x0410`, kernel-granted surface and keyboard input ownership, persistent keyboard delivery, keyboard editing and Ctrl+Alt+T single-instance focus; it is host-tested and QEMU/OVMF-tested. `date`, `reboot`, `shutdown`, tabs and desktop integration are not implemented. The uniprocessor reference scope and deferred advanced features in [KERNEL-ARCHITECTURE-SCOPE.md](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md) are the reference scope used for the recorded validation; the document's mixed approval/recommendation wording remains open as Q-013 in [NOVA-OS-PROJECT-DECISIONS.md](documentation/development/NOVA-OS-PROJECT-DECISIONS.md). Classification for that reference scope: **Kernel foundation complete for the uniprocessor reference scope, physical hardware validation outstanding.** See [TERMINAL-IMPLEMENTATION.md](documentation/terminal/TERMINAL-IMPLEMENTATION.md), [KERNEL-COMPLETION-REPORT.md](documentation/reports/KERNEL-COMPLETION-REPORT.md), [KERNEL-V1-READINESS.md](documentation/reports/KERNEL-V1-READINESS.md) and [EVIDENCE-INDEX.md](documentation/reports/EVIDENCE-INDEX.md). K4 and Phase 3 are complete and QEMU-verified. Read-only storage and FAT layers are complete through the mount boundary at their recorded milestones; earlier CI run IDs below remain historical for those commits.
**Important:** The claims below come from the source, the recorded tests and the recorded ISO and QEMU runs. Checks made only by this documentation reconciliation are labelled as such.

This is the detailed evidence record. The root [README](README.md) has the short overview and links back here.

## Pipeline reliability, badge audit and ISO artifact layout (2026-12-18)

- **ISO artifact layout:** local ISO artifacts now use three sibling directories
  directly under `build/`: `build/production/`, `build/testing/` and
  `build/known good ISO/`. `build/testing/` retains the current testing
  candidate and its previous version with JSON manifests, SHA-256 files and
  validation evidence. `build/known good ISO/` preserves both existing
  known-good ISOs, their checksums and new JSON manifests; the existing ISO
  bytes and hashes are unchanged. `build/production/` exists for an eventual
  owner-approved public production release and currently has no ISO; the
  testing candidate is not a released production ISO and is not promoted.
- **FreeBSD tooling repair:** the FreeBSD VM check failed because the action's
  rsync preserved host runner ownership while commands ran as root in the
  guest, so Git 2.56.1 rejected `git ls-files`; link checking also silently
  fell back to filesystem walking. The workflow now sets the synced workspace
  as a Git safe directory in the guest, prints FreeBSD/Python/Git/workspace and
  commit identity, verifies the commit matches `$GITHUB_SHA`, and runs the
  compileall, CLI help, links and verify sequence twice. Link and media checks
  now fail instead of silently skipping tracked-file validation when Git
  metadata is present. The repaired job passed both tooling passes on
  `95f2ec2` (run `50200191134`), then `continue-on-error` was removed and the
  job became a blocking required CI job named `FreeBSD tooling check`. Run
  `50201312949` on `4f60b4c` passed all six jobs, including the blocking
  FreeBSD tooling check. Its scope is Python tooling and repository checks
  inside a FreeBSD 15.2 VM only; it is not a native FreeBSD Rust build or
  QEMU boot.
- **Badge semantics and reliability:** `validation-overall.svg` is now labelled
  `COMPLETE VALIDATION` and aggregates all six tracked validation jobs plus
  workflow completeness, so a failed tracked job cannot be hidden by a green
  GitHub workflow conclusion caused by `continue-on-error`. The new
  `validation-workflow.svg` badge separately reports GitHub's actual workflow
  result; host, QEMU/OVMF and FreeBSD states remain separately visible. The
  badge workflow only commits changes under `assets/badges` (including new
  untracked files), keeps its concurrency and anti-loop guards, and the custom
  NOVA artwork and offline safety checks are unchanged. Badge workflow run
  `50202126001` succeeded and recorded validation run `50201312949` with all
  six jobs passing. See [assets/badges/README.md](assets/badges/README.md).
- **Final testing candidate:** after the pipeline changes were committed, the
  testing ISO was rebuilt from the final clean pushed source tree and all
  seven sequential QEMU tests passed. The manifest, checksum and validation
  record under `build/testing/` are authoritative for its exact source commit,
  SHA-256 and test results; the local host check also passed the expanded
  161-test Python suite.
- **Scope limits:** physical hardware is **NOT RUN**; audible startup audio is
  **NOT RUN** because no production HDA playback service exists. QEMU TCG
  results are not physical-hardware evidence.

## Stabilization: single production boot entry, isolated diagnostics, startup optimization and cleanup (2026-12-17)

This owner-approved stabilization change is committed on `main` as
`606de54701898a11af4f5f0883afc753a04b5429` and is not promoted.

- **Production ISO and boot flow:** the production ISO contains exactly one
  Limine 12.11.3 entry named `NOVA OS` (`default_entry: 1`, `timeout: 0`) and
  one normal kernel `/boot/limine/nova-kernel`; it auto-boots without a menu
  wait or input. `core/project.py` separates production metadata from
  diagnostic definitions. The explicit runtime-asset allowlist packages
  `/assets/audio/startup/startup-chime.wav` and
  `/assets/fonts/spleen/{spleen-8x16.bdf,LICENSE,AUTHORS}`; repository
  branding, badges, docs and README files are not packaged.
- **Isolated diagnostics and storage separation:** the suite runs seven
  sequential tests: `normal`, `storage_probe`, `exception`, `page_fault`,
  `block`, `driver` and `dma`. Normal, driver and DMA boot the production ISO
  (`normal` attaches no disk). The `storage_probe`, `exception`, `page_fault`
  and `block` tests build temporary single-entry diagnostic images outside the
  repository and remove them; the storage-probe and block tests attach
  disposable disks. The production supervisor never launches or waits for the
  storage probe. It starts the trusted storage service, queries
  `STORAGE_OP_VOLUMES` once over IPC and reports the real state; on a diskless
  normal boot it logs `[SVC] Storage service: no device.`, `[SVC] Storage
  service volumes: 0` and `[SVC] Supervisor storage state: no device.` and
  continues. The probe path and probe service are compile-time gated behind
  the kernel `storage-probe-test` feature; production builds contain no probe
  path or strings. The probe source remains in `tests/probes/storage-probe/`.
- **Startup overlay and audio asset:** the native startup overlay renders real
  supervisor progress, uses dirty-band presentation for header/stage/progress
  updates, keeps full frames for initial, error and completed READY frames,
  and holds the completed frame for about 1.0 s (`READY_HOLD_STEPS` 3 -> 2 at
  50-tick steps). The original NOVA startup WAV replaces the old chime:
  384,044 bytes, SHA-256
  `d3abc727c9794e97381be4351ac3db801656fa3bfecf2a4be48e73007ee3da0e`,
  2.0 s, 48 kHz stereo PCM16, peak 12,750 (~38.91% FS), RMS 3,870.42, no
  clipping, zero silent endpoints, no generator script in the repository.
  Startup sound remains disabled by default and settings policy is preserved.
  Only the host-testable `nova-audio` core exists; there is no production HDA
  playback service, so audible QEMU playback is **NOT RUN** and the startup UI
  reports Audio as Pending `Not configured`.
- **Measured startup changes (Windows host, QEMU TCG):** measured on the
  development host (Windows 11 Home AMD64, AMD Ryzen 7 7435HS 8C/16T,
  16,849,264,640 bytes RAM, QEMU 11.1.0 TCG q35 512 MiB, tracked OVMF). Five
  stages (QEMU launch -> firmware handoff -> kernel entry -> startup first
  display -> completed state -> Terminal prompt) improved from 1.952 / 0.782 /
  30.277 / 7.440 / 2.420 s (total 42.871 s) to 2.631 / 0.744 / 12.797 / 1.662 /
  1.884 s (total 19.718 s) on the final clean candidate build (commit
  `606de54`); an earlier optimized provisional run measured 20.616 s. Single
  runs vary by about one second: the launch-to-firmware stage was 0.66 s slower
  in the final run while the total fell by 23.15 s (54.0%). ECAM validation
  cost fell from about 19.5 s to about 4.85-5.27 s via the validated
  page-table-base cache and single-pass reserved-window validation; final
  serial markers report 256 buses scanned, 8,209 configuration reads, 5
  devices found and the 5-of-5 legacy comparison passed. Startup dirty-band
  rendering reduced first-display-to-completed from 7.440 s to 1.484-1.662 s.
  Details and method are in [BOOT-PLAN.md](documentation/boot/BOOT-PLAN.md).
- **Badge rounding:** language percentages now use exact integer arithmetic,
  one decimal, round-half-up to match GitHub display precision while keeping
  the complete byte inventory. Current display: Rust 91.4%, Python 8.3%,
  PowerShell 0.2%, Shell 0.1%, Linker Script 0.1%; a positive value rounding to
  0.0 shows `<0.1%`, zero `0%` and total zero `unavailable`. Exact bytes remain
  in `assets/badges/data.json`; the existing badge workflow refreshes after
  validation on `main`; no new generator or `.gitattributes` change was added.
  Rounding tests pass (`python core/badges.py --check`).
- **Cleanup and artifact state:** `nova clean` now removes `core/__pycache__`
  by default; `--include-target` removes `target/` and `devtools/target/`.
  Candidate/known-good ISOs, manifests, checksums, validation evidence and boot
  inputs are preserved. The known-good ISOs remain unchanged (see below); the
  clean candidate in `build/testing/` passed all seven tests but is **not
  promoted**.

## Capability, IPC and read-only storage-service milestone (2026-12-17)

> **Superseded detail:** this section records the earlier milestone state in
> which ordinary boot ran an ordinary storage probe. The stabilization section
> above supersedes it: the production supervisor now starts the startup overlay
> and storage service, queries real volume state, and never launches the probe;
> the probe runs only in the isolated `storage_probe` diagnostic test.

This historical milestone was implemented on baseline
`68f36770faea6df66dd57a0b293d1b2d6bc46151`; its earlier provisional candidate
was built with `source_dirty: true` and is superseded by the clean
stabilization candidate above. ABI `0x0410` adds calls 17-27 with four-argument versioned records:
per-process generation-tagged handles (32 slots), explicit object types and
rights, bounded synchronous copy-through IPC (Option A: endpoint create, send,
call, receive, reply, cancel; 512-byte payloads; four transfer descriptors;
one-shot reply handles; timeout, cancellation, peer death and deterministic
teardown), read-only block info/read (4 KiB maximum, 4 KiB static scratch
buffer), and trusted-service start. Calls 0-16, fixed layouts and the
four-entry process snapshot are unchanged. The exit-status/error collision is
resolved: `SYS_EXIT` rejects the top-five error values with `ERROR_ARGUMENT`,
new calls return zero with detailed signed 32-bit `STATUS_*` in the response
record, and host tests cover the rule.

In that superseded milestone, ordinary boot started a minimal ring-3 supervisor with one kernel-granted
`ServiceControl` handle. It starts the trusted ring-3 storage service (which
alone receives a read-only block handle), runs an ordinary storage probe with
a rights-limited endpoint capability, waits for probe exit 0, then starts the
Terminal. The storage service reuses `nova-storage` and `nova-filesystem` for
GPT/FAT parsing, mounts, path normalization and generation-tagged file and
directory handles; it serves versioned read-only volume, mount, directory,
stat, open, read and close requests over IPC. The probe verifies 3 volumes, 3
directory enumerations, 10 reads and 21 negative checks, including invalid and
stale handles, unauthorized block access, invalid IPC pointers, timeout and
unauthorized service start. The disposable disk hash is unchanged. The
filesystem remains read-only; there is no kernel VFS, kernel file syscall,
writable storage or disk-backed ELF loader. The storage-service file-read IPC
boundary exists, but Stage E disk-backed execution is not implemented.

Memory accounting was reconciled from the candidate ELF and QEMU logs: the
normal kernel image is 1,060 pages (4.14 MiB) and already contains the 320,832
bytes of embedded ELF files in `.rodata`; the separate 56-frame embedded-image
allowance is removed as a double count (56 frames is the Terminal's loaded
image pages). The 1 MiB heap is 256 separately allocated frames, not `.bss`.
The measured allocator baseline is 280 frames and normal steady state with
supervisor, storage service and Terminal is 398 frames (1,458 frames / 5.70
MiB including the kernel image). Existing process, task, frame, table, heap
and loader limits are unchanged; only the trusted storage service receives an
explicit 8-page (32 KiB) stack after the default 16 KiB stack faulted in nested
GPT/FAT parsing with live 4 KiB sector buffers. Full accounting is in
[KERNEL-VIRTUAL-LAYOUT.md](documentation/memory/KERNEL-VIRTUAL-LAYOUT.md).

The historical candidate ISO for this superseded milestone was built from a
modified tree on base `68f3677`: 26,587,136 bytes, SHA-256
`acef814c9f918d64003daef98e7d454121ad847bc3972bb22a6af52a606a2a55` (manifest
records `source_commit` `68f3677` and `source_dirty: true`). All six then-defined QEMU/OVMF
entries (normal, exception, page-fault, block, driver and DMA) passed on
2026-12-17 against that ISO. The normal entry verified
`volumes=3 dirs=3 reads=10 negative=21`, no service/probe/supervisor failure
markers, no legacy ATA/storage/GPT/partition/FAT markers, and an unchanged
disposable disk. The validation evidence is
`build/testing/nova-os-uefi-candidate.validation.json`. The candidate is
unpromoted and the known-good ISO is untouched.

Local validation recorded for that earlier tree: 1,255 workspace tests, 113 Python tooling
tests, formatting, host/freestanding/block-test/exception-test/page-fault-test
Clippy, `nova verify`, links, badge/language-panel check, Markdown lint and
`git diff --check` passed. Complete language reporting now uses the generated
`assets/badges/generated/languages.svg` panel from the GitHub Languages API;
the existing badge workflow refreshes it. The historical CI-verified baseline
and earlier candidate evidence below remain unchanged.

## Scheduler blocking and sleeping milestone (2026-12-16)

The preemptive scheduler now uses explicit Ready, Running, Blocked and Sleeping
states from the host-tested `nova-sched` policy crate, with a fixed
`KeyboardInput` wait descriptor, timed sleep deadlines and a dedicated idle
loop. An empty Terminal keyboard queue blocks only the Terminal task; the
keyboard IRQ queues an event and wakes the exact blocked owner, and resume
context revalidates ownership, process state, address space and the writable
user range before peeking, copying and popping the event. A copy fault keeps the
event queued and a revoked owner returns `ERROR_PERMISSION`. Parent exit/fault
cleanup cancels blocked and sleeping descendant waits, clears the slot and
rejects stale wakes. The normal QEMU entry verifies immediate read, real
injected-key blocking with a survivor task, copy fault, revocation,
blocked-frame corruption, sleep timer, wait idle, cleanup while sleeping,
cleanup while blocked and MXCSR rejection; a test-only 250-tick fallback keeps
manual boots from hanging and the harness rejects the fallback marker. The
current clean candidate ISO was built from `2080ca0` (23,678,976 bytes, SHA-256
`f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`); all six
QEMU entries passed on 2026-12-16. The candidate is unpromoted and the known-good
ISO is unchanged. See [SCHEDULER.md](documentation/scheduling/SCHEDULER.md),
[CONCURRENT-USER-PREEMPTION.md](documentation/scheduling/CONCURRENT-USER-PREEMPTION.md)
and [EVIDENCE-INDEX.md](documentation/reports/EVIDENCE-INDEX.md).

## Latest Terminal milestone (2026-12-16)

The native Terminal now provides ten built-in commands. ABI `0x0410` adds four
bounded read-only information syscalls (`SYS_SYSTEM_INFO`, `SYS_MEMORY_INFO`,
`SYS_PROCESS_INFO`, `SYS_UPTIME_INFO`) for `system`, `memory`, `processes` and
`uptime`; unavailable data is shown as unavailable, never as zero. The earlier
security hardening remains: per-process surface and input ownership, malformed
and unauthorized syscall probes (43 checks), and intentional exit/fault
containment coverage. Local verification on the current tree passed 1,214
workspace tests, 114 Python tooling tests, all required Clippy, formatting,
repository, link, badge and Markdown checks, and the full six-entry QEMU/OVMF
suite against clean candidate ISO
`f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`
(23,678,976 bytes) built from `2080ca0`. The candidate is unpromoted and the
known-good ISO is unchanged. Implementation commit `1e72a6b` passed GitHub
Actions run `49893573628` with all six jobs successful; later commits have
their own runs. See
[TERMINAL-IMPLEMENTATION.md](documentation/terminal/TERMINAL-IMPLEMENTATION.md),
[TERMINAL-DESIGN.md](documentation/terminal/TERMINAL-DESIGN.md) and
[EVIDENCE-INDEX.md](documentation/reports/EVIDENCE-INDEX.md). Older baseline
evidence paragraphs below remain historical records of the `6bc1900` /
`9df663db` and `08e70d8` passes.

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
| Kernel heap | Complete, host-tested, QEMU-tested; physically untested | 64-byte block bitmap over the fixed 1 MiB window with guard pages and marker-bitmap validation. Access uses an interrupt-safe atomic lock and closure guard; duplicate initialization is rejected. `nova-memory` has 311 host tests in the current tree. No `alloc` integration and no growth. |
| Interrupt-controller discovery (K4.1) | Complete and QEMU-verified | ACPI RSDP, XSDT and MADT parsing reports the local APIC base, 1 local APIC, 1 I/O APIC and 5 interrupt overrides. This milestone covers discovery only; controller programming follows in K4.4 and later routes. |
| APIC groundwork (K4.2) | Complete and QEMU-verified | `IA32_APIC_BASE` matches the MADT local APIC address. The local and I/O APIC one-page MMIO windows validate. This groundwork milestone reads no controller register; register reads follow in K4.3. |
| PAT/UC mapping and APIC register access (K4.3) | Complete and QEMU-verified | PAT entry 4 is uncacheable. A 33-page APIC virtual window has unmapped guards. Local APIC ID, version, spurious vector and task priority are read. I/O APIC ID and version are read. |
| Local APIC timer and controlled IRQ route (K4.4) | Complete and QEMU-verified | Three timer ticks and ten PIT interrupts were delivered through real gates and local APIC EOI. Sources are masked and interrupts are disabled after the test. |
| General IRQ registration and dispatch (K4.5) | Complete and QEMU-verified | `nova-irq` registers one handler per device vector, rejects reserved and duplicate vectors, and dispatches the K4.4 timer and PIT routes. The boot test matched registry counters to handler counts with 0 unhandled interrupts. |
| Calibrated timer and single-core scheduling (K4.6) | Complete and QEMU-verified | The local APIC timer is calibrated against the PIT and TSC to 628,418 counts per 100 Hz tick. The timed window delivered 5 ticks at 98 Hz. A round-robin scheduler with 3 kernel task records passed its policy test. This milestone defined the policy; context switching was added in K4.7 and preemption in K4.8. |
| IRQ controllers and timer | Partial: local APIC timer, PIT route and PS/2 keyboard IRQ1 route | The local APIC timer runs at a calibrated 100 Hz tick; the PIT path is verified through the registry; the PS/2 keyboard driver routes ISA IRQ1 through I/O APIC GSI1 to vector `0x61` (Kernel v1, CI-verified at `2d5f922`; physically untested). There is no general device IRQ allocation or MSI-X/INTx fallback. |
| PCI/ACPI discovery | Partial: D3.1 through D3.6 complete in QEMU; no ACPI namespace | Legacy PCI and ECAM both report 5 devices in QEMU. ACPI discovery passes. SATA and SMBus BARs are decoded, sized and claimed; the display BAR is skipped. One QEMU `edu` device is matched, mapped, given an MSI and used for constrained DMA; the ATA PIO path supports read, write and flush behind the storage service, and driver IDs align with the device-manager catalog. There is no ACPI namespace, general driver model or IOMMU. |
| ACPI table foundation (D3.1) | Complete and QEMU-verified | Validated table view, FADT, MCFG and DSDT. 47 `nova-acpi` tests. QEMU: FADT revision 3 (244 bytes), DSDT 8428 bytes with a valid streamed checksum, one ECAM region for segment 0 buses 0 through 255 at `0xe0000000`. AML is not interpreted. |
| PCI Express ECAM access (D3.2) | Complete and QEMU-verified | One 1 MiB bus window at `0xffffb00000000000`, read-only, no-execute and uncacheable through PAT, between guard pages. All 256 pages are checked against the reserved memory map in one pass; later buses remap the leaves in place and invalidate them; a validated table-base cache in `PageTableFrameStore` is invalidated on release. QEMU: 256 buses, 8209 reads, 5 devices; all 5 match legacy enumeration; measured ECAM probe cost fell from about 19.5 s to about 4.85-5.27 s on the Windows TCG host. The window is unmapped after the probe. No writes, BARs, bus mastering, DMA or driver claims. |
| PCI BAR and resource validation (D3.3) | Complete and QEMU-verified | `nova-drivers` decodes I/O, 32-bit and 64-bit BARs. Sizes use a controlled all-ones probe with command decode disabled, full restore and read-back checks. A failed restore halts boot. A fixed resource table rejects unknown sizes, invalid sizes, overlaps, misalignment and overflow; memory BARs may not overlap RAM, ACPI, kernel or framebuffer. QEMU: SATA BAR4 I/O 0x6040/32, SATA BAR5 memory 0x81010000/4096, SMBus BAR4 I/O 0x6000/64; 3 claimed, 0 rejected. Display skipped. D3.3 itself maps or initializes no BAR. |
| Driver matching and MSI (D3.4) | Complete and QEMU-verified | Fixed descriptor registry matches QEMU `edu` `1234:11e8`; claimed BAR0 is mapped read/write uncacheable with checked guards; MSI capability is bounded, saved and restored; vector `0x60` delivers one interrupt that the handler acknowledges. QEMU: ID `0x10000ed`, liveness `0x5a5aa5a5`, one interrupt, cleanup complete. |
| Constrained DMA (D3.5) | Complete and QEMU-verified | Host-tested range validation checks address limit, transfer size, alignment, zero length, capacity and overflow. One 4 KiB page was round-tripped through `edu`; bus mastering was masked, enabled and restored; completion was polled with a timeout. No IOMMU and no isolation claim. |
| Read-only ATA PIO (D3.6) | Complete and QEMU-verified | Read-only ATA transport is available on ordinary boot only through the trusted ring-3 storage service's kernel-granted block capability; the diskless normal QEMU test reports real no-device state. The dedicated `block-test` diagnostic image keeps the exhaustive i440fx test: primary master, IDENTIFY and LBA28 READ SECTOR, 512-byte sectors, polling. A disposable 1 MiB image produced matching first/middle/last checksums, bounds and length checks, and an unchanged SHA-256. This row is the read-only milestone: the driver now also supports LBA28 writes and CACHE FLUSH with time-based timeouts (IDENTIFY 5 s, PIO 10 s, FLUSH 15 s), and the trusted ring-3 storage service provides a writable FAT32 runtime system volume (2026-12-20). |
| Read-only block abstraction (Phase 4 item 1) | Implemented, host-tested, QEMU-verified | `nova-storage` provides `Geometry`, `BlockDevice` and `BlockReader` with checked capacity, range, alignment, size and transfer-limit rules. 13 block tests use an in-memory device. The ATA backend implements `BlockDevice`; block-test reads first/middle/last sectors through the generic reader. No write API, allocation or filesystem. |
| Read-only GPT validation (Phase 4 item 2) | Implemented, host-tested, QEMU-verified | `nova_storage::gpt` validates the protective MBR, primary and backup headers, header and entry-array CRC32, usable ranges, overlaps, duplicate GUIDs and UTF-16LE names. Entries are published only through a caller-owned `PartitionList`, and transport errors outrank malformed-table results when both copies fail. 43 GPT tests. The block-test boot validates a two-partition disposable GPT through ATA and confirms both copies and an unchanged image. No write, repair or physical-hardware test; this layer does not mount (mounting is a separate read-only filesystem layer above). |
| Bounded partition view (Phase 4 item 3) | Implemented, host-tested, QEMU-verified | `nova_storage::partition::PartitionView` exposes one parser-validated GPT entry as a bounded read-only block device. Logical block zero is the partition start; block count, block size, transfer limit and alignment describe the partition only. Relative LBAs use checked arithmetic. 21 partition tests record every absolute LBA the transport sees. The block-test boot reads `NOVA-DATA`, and the harness compares the payload checksums with the image. No filesystem or write in this layer; read-only FAT and mount layers sit above it. |
| Storage trust-boundary hardening (Phase 4 item 4) | Implemented, host-tested, QEMU-verified | `PartitionEntry` has private fields and read-only getters, and only the parser builds it, so a fabricated range cannot become a partition. `PartitionView::from_range` was removed and `nova_storage::range::BlockRange` is a separate generic range that makes no GPT claim. `gpt::parse` fills a caller-owned `PartitionList` and leaves it empty on every error; `GptError::BothCopiesFailed` keeps both read failures and `GptError::EntryArrayChanged` reports a changed array. Entry extension bytes have an explicit policy. 91 storage tests at that close-out. |
| Read-only FAT volume validation (Phase 5) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_storage::fat` validates FAT12, FAT16 and FAT32 boot sectors through a parser-validated `PartitionView`. It checks the variant thresholds, BPB consistency, checked geometry, FAT entry capacity, FAT32 extended flags and root cluster, FSInfo, and a declared backup boot sector. `FatVolume` has private fields and no public constructor. 67 FAT tests; QEMU reports the expected geometry for all three variants on a 40 MiB disposable GPT image. GitHub Actions run `49385055055` passed all six jobs. This metadata layer has no mount, directory, file or write path; the filesystem layer above it now enumerates directories. |
| Read-only FAT table and chains (filesystem submilestone) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_filesystem::fat` consumes the validated `FatVolume` and the same bounded `PartitionView`. It decodes packed FAT12 entries across sector boundaries, FAT16 little-endian entries and FAT32 low-28-bit entries, selects copy 0 or the active FAT32 copy deterministically, and bounds every chain by the data-cluster count. 23 original host tests; the block entry reports table, entry and chain results for all three variants and the harness compares them with independent expectations. GitHub Actions run `49395599140` passed all six jobs. No mount, file, copy comparison, repair or write at this layer. |
| Read-only FAT file content (filesystem submilestone) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_filesystem::fat::file` adds `FileReader` and `FatTable::open_file`. A validated `DirectoryEntry` opens a regular file; the complete chain is validated before any data sector is read. The reader streams the declared size through caller-owned buffers with one bounded sector buffer, never exposes bytes past the declared size, accepts extra clusters without reading them and rejects directory entries, short chains and invalid or cyclic chains. 16 new file tests; 93 `nova-filesystem` tests total. QEMU reads a small, multi-cluster, fragmented, partial-final-sector and empty file in FAT12, FAT16 and FAT32 and rejects a bad-chain file before data reads. Local six-entry suite passed; disposable image SHA-256 unchanged. GitHub Actions run `49444770796` at `442c70b`→`c1528f6` passed all six jobs. No mount, path resolution, copy repair or write. |
| Read-only FAT path resolution (filesystem submilestone) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_filesystem::fat::path` adds `resolve_path`, `resolve_path_utf16`, `open_file_path` and `open_file_path_utf16`. Absolute `/` paths are pre-validated with 1024-unit path, 32-component and 255-unit component limits, then resolved iteratively through validated directories; `.`/`..`, traversal through regular files and opening directories are rejected. Matching uses validated UTF-16 long names and short 8.3 names with documented ASCII-only folding; no Unicode normalization is claimed. Lookup stops at the first match and reads only required directory sectors; regular files open only through `FatTable::open_file`, so failed lookups never read file data. 14 new tests; 107 `nova-filesystem` tests and 879 workspace tests pass. QEMU resolves six successful and seven failed paths per FAT variant; the harness checks sizes, chain lengths, read counts, checksums and failure reasons. Local six-entry suite passed; disposable image SHA-256 unchanged. GitHub Actions run `49450221718` at `c7b9e1d` passed all six jobs; QEMU fixture commit `3291643`. No mount, VFS, file descriptor table, permissions or write path. |
| Read-only FAT mount boundary (Kernel v1) | Implemented, host-tested, QEMU-tested in block entry, CI-verified at `2d5f922`; physically untested | `nova_filesystem::fat::mount` adds `ReadOnlyFatMount<D>` (validates its own `PartitionView`, owns `FatVolume`), `FileHandle`, `MountError` and a fixed table of `MAX_OPEN_FILES = 8` generation-checked handles. `open_path`/`open_path_utf16` resolve implementation-validated paths, reject root and directories, and validate the full chain before a slot changes; `read` returns at most the remainder of the current logical sector without filling past the declared size, fails without advancing the offset, and returns zero at EOF; `close`, `file_offset` and `file_size` complete the API. 14 new mount tests; `nova-filesystem` now has 121 tests. The block-test entry mounts FAT12, FAT16 and FAT32 and the harness independently checks a two-call 13-byte read, a long-name empty file, interleaved 600-byte/300-byte reads, path/non-regular/chain rejections, table-full and stale-handle rejection, and zero handles at release. Local block QEMU boot passed on 2026-12-15. Reads reopen and skip from offset zero (O(offset) I/O amplification); there is no cache, VFS, permissions model, file syscall or write path. |
| Read-only FAT directories and long filenames (filesystem submilestone) | Implemented, host-tested, QEMU-verified, CI-verified | `nova_filesystem::fat::directory` enumerates fixed FAT12/FAT16 roots and FAT32 root and subdirectory chains. It parses short 8.3 entries and reconstructs validated long filenames as bounded UTF-16 code units. It maps the `0x05` name escape, validates every first cluster and directory size, rejects non-dot directories without a cluster, and bounds fixed-root and cluster-data reads. It also rejects reserved long-name ordinal bits and malformed short 8.3 names (empty base, invalid padding, forbidden characters and misplaced dots) with typed errors while preserving OEM bytes. 77 `nova-filesystem` tests total; the block entry reports root and subdirectory entries, long-name code units and summaries for all three variants, and the harness compares every value and requires one malformed sequence to fail with the expected reason. The full local six-entry QEMU suite passed; the disposable image SHA-256 was unchanged. GitHub Actions run `49432990430` at `c0f2969` passed all six jobs. The earlier short-name layer is CI-verified at `880e0f8` (run `49422208704`); its evidence commit `7c5ad51` passed run `49423303395`. No mount, copy repair or write. File-content streaming is provided by the file-content submilestone above. |
| Driver framework | Minimal descriptor framework plus QEMU-verified kernel drivers | Descriptor registration and matching, one BAR handoff, one MSI route and one DMA policy exist for `edu`. The PS/2 keyboard driver owns its own i8042 initialization and IRQ1 route rather than using the descriptor framework. QEMU-verified drivers now cover ATA PIO, PS/2 keyboard and mouse, xHCI USB HID, Intel HDA audio, VirtIO-net and the framebuffer, with a ring-3 device-manager inventory. No unload, general resource manager, MSI-X, INTx fallback, IOMMU or physical-hardware support. |
| GPU driver or acceleration | Not implemented | Firmware framebuffer remains the only display path. |
| Storage/filesystems | Read-only validation stack plus writable FAT32 runtime system volume | One generic read-only reader over one ATA primary master in QEMU. LBA28, one sector per polled command. GPT revision 1.0 validation is complete, one parser-validated partition can be read through its own bounded device, FAT12/FAT16/FAT32 volume metadata can be validated through that view, FAT entries and bounded chains can be read, short and long directory entries can be enumerated, regular file contents can be streamed, absolute paths can be resolved, and `ReadOnlyFatMount` serves up to eight generation-checked file handles with two-call and interleaved reads verified in the block entry. The public API cannot fabricate a partition, FAT volume, entry, chain, directory or mount; mount errors leave the handle table unchanged and failed reads do not advance offsets. The ring-3 storage service provides a writable FAT32 runtime system volume on the ATA PIO system disk for runtime logs, settings, accounts, the package database and the setup marker. There is no general VFS, kernel file syscall, permissions model, cache, crash repair or physical-disk verification. |
| Context switching (K4.7) | Complete and QEMU-verified | Cooperative switch milestone: saves callee-saved registers, changes the stack, and ran two tasks in the order `A B A B` with four switches before returning to boot. Timer preemption and user-frame switching were added in K4.8 and the concurrent test below. |
| User process model (K4.11) | Complete and QEMU-verified | Private page-table root with shared kernel mappings; user code and stack frames; scheduler task D of kind User; exit code 7; kernel root restored. K4.12 to K4.15 replaced the one-off process with the general path below. |
| ELF64 user-program loader (K4.12) | Complete and QEMU-verified | `nova-elf` validates static x86-64 `ET_EXEC` images with checked arithmetic and a 64 MiB user window. Loader maps per-segment permissions, zero-fills memory, creates a 16 KiB NX stack and validates the entry. 32 host tests. Four images load and run in QEMU. |
| Syscall ABI and user-pointer checks (K4.13) | Complete, host-tested and QEMU-tested; hardened in Kernel v1, the completion pass and ABI `0x0410`; physically untested | 52 calls numbered 0-51; the K4.13 milestone started with seventeen calls: ping, add, version, exit, get-PID, serial write, spawn, wait, yield, get-parent-PID, surface-info, surface-present, key-read, system-info, memory-info, process-info, uptime-info; the full ABI `0x0410` list is in [SYSCALL-ENTRY.md](documentation/syscalls/SYSCALL-ENTRY.md)), ABI `0x0410`, five error classes. The Terminal display/input and read-only information calls use checked user-buffer validation and copy helpers; the surface is bounded to rectangles of at most 16,384 XRGB8888 pixels and `SYS_KEY_READ` peeks a queued event or parks the task `Blocked` with a fixed `KeyboardInput` wait; the keyboard IRQ queues the event and wakes only the exact owner, and resume context revalidates ownership, address space and the writable user range before copying and popping the event (a copy fault keeps the event queued). The four information calls validate exact record length, active ring-3 Running caller, live address space and writable user range before copying snapshots. Every buffer page is permission-checked before a copy. Ring 3 rejects kernel, noncanonical, unmapped and overlong buffers. `SYS_ADD` uses checked addition and returns `ERROR_ARGUMENT` on overflow or an error-range result; the dispatch entry preserves required registers across the Rust call. Host and QEMU tests cover error-range rejection, DF=1 `SYS_WRITE`, frame validation, `RFLAGS.NT` sanitization and malformed information-call buffers. |
| Process lifecycle and reclamation (K4.14) | Complete, host-tested and QEMU-tested; hardened in Kernel v1 and the completion pass; physically untested | `nova-process` enforces six states, monotonic PIDs below the syscall error range and legal transitions (29 tests). AddressSpace traverses only owned table and leaf frames, validates shared-table reads through the active owned tree, rejects empty roots, intermediate USER/WRITABLE entries and LA57, never releases shared kernel frames and invalidates the TLB. Leaf unmap always reports the unmapped page and records pending cleanup on release failure; cleanup is retryable for owned and adopted tables. Failed process cleanup is queued, releases the scheduler task slot before destroy and retries; missing PIDs are not queued. A parent exit or fault reaps its descendant subtree, and `ProcessTable::destroy` rejects a process with live children. QEMU covers 7 sequential spawn children, 4 orphan cycles with 4 reaped descendants, 9 scheduled children with exact parent PIDs, wait-idle, cleanup-while-sleeping and cleanup-while-blocked descendant reaping with stale-wake rejection, and allocator frame reclamation. |
| Isolation, W^X and user faults (K4.15) | Complete, host-tested, QEMU-tested and CI-verified; hardened in Kernel v1 (`2d5f922`); physically untested | Cross-process reads and writes, kernel reads, code writes, `UD2` and stack execution all terminate only the offending process with recorded vector, error and address. Code is read-only/executable; stacks are NX. Only contained user-fault vectors are classified as user errors; NMI, double-fault and machine-check remain fatal. During concurrent execution a fault ends only the current user task and restores the kernel root. |
| User mode (K4.10) | Complete and QEMU-verified | Initial ring-3 milestone: one program on two user pages checked two syscall results and exited with code 7. Per-process address spaces and the ELF64 loader were added in K4.11 to K4.15 and are covered below. |
| Syscall entry (K4.9) | Complete and QEMU-verified | Initial ring-0 `int 0x80` gate test with 3 calls: ping, add and version returned the expected values, an unknown number was rejected and 1952 calls ran under preemption. Ring-3 syscall entry and user-pointer checks followed in K4.10 to K4.13 and the concurrent user test. |
| Preemptive scheduling (K4.8) | Complete and QEMU-verified | Initial kernel-task timer preemption milestone: eight switches in the order B A B A B A B A, both loops advanced, and preemption was disabled after the test. Concurrent ring-3 preemption below uses the same timer route. |
| Scheduler, processes and user mode | Implemented and QEMU-tested; physically untested | Round-robin policy, kernel task records, cooperative switching, timer preemption, ring 3, ELF64 loading, validated syscalls, process lifecycle, reclamation and isolation exist. Two independent ring-3 processes run concurrently under timer preemption with CR3 switching, per-task interrupt frames, per-task `FxSaveArea` x87/SSE state and exit-code collection. Bounded `SYS_SPAWN`/`SYS_WAIT`/`SYS_YIELD`/`SYS_GETPPID` process creation and wait are QEMU-tested with subtree reaping, cleanup retry, saved-slot frame containment and frame reclamation. There is no SMP, signals, thread API or general file descriptor table. The uniprocessor reference scope and deferred features are in the [architecture scope report](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md); that scope remains the approved reference scope. Current candidate and validation records are local under `build/testing/` (validation JSON at `build/testing/nova-os-uefi-candidate.validation.json`) and documented in [EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md); the `6bc1900` completion-pass candidate and run `49692611748` are historical records (see [the completion report](documentation/reports/KERNEL-COMPLETION-REPORT.md)). |
| Concurrent ring-3 preemption (Kernel v1) | Implemented and QEMU-tested; physically untested | `kernel/src/user_sched.rs` owns a separate scheduler and task slots so the sequential loader tests stay unchanged. The timer interrupt saves the 22-word frame on the TSS ring-0 stack, advances round-robin, switches CR3 and resumes the selected frame through `iretq`; `SYS_EXIT` and contained faults finish a task and either resume the next task or restore the boot root/context. Images P and Q set DF, exercise `RFLAGS.NT` syscall sanitization, load PID-derived XMM0/MXCSR/x87 control values and verify them across preemption, then run 500,000 iterations of `SYS_ADD` with `SYS_GETPID` and `SYS_EXIT`; the test requires at least 6 preemptions, FPU/SSE isolation and equality of the allocator frame count before and after. Image Z and the test-only `CORRUPT_SAVED_FRAME` hook prove that a corrupted saved resume frame is rejected before resume; the harness requires the distinct saved-slot marker, the offending RIP and exactly two contained concurrent-user faults (timer-frame and saved-slot tests). The harness also parses process PIDs, exit codes, preemptions, spawn/orphan counters and FPU/spawn pass markers. Yield and wait paths with no runnable task contain the fault; `finish_to_boot` terminates and detaches a still-running active task. The test allocates fixed task slots and one shared TSS RSP0 stack; syscall and interrupt gates clear IF before using it. |
| Execution and kernel hardening (Kernel v1 and completion pass) | Implemented, host-tested and QEMU-tested; physically untested | User entry uses a `global_asm!` trampoline that builds an `iretq` frame with IF set. User-fault filtering handles only contained user-fault vectors; invalid saved ring-3 resume frames terminate only the offending task. Address-space creation and verification require an owned root, reject missing shared kernel/HHDM/APIC mappings, empty roots, intermediate USER/WRITABLE flags and LA57, and reject corrupted leaf entries. `SharedTableReader` validates through the active owned tree and rejects unaligned, non-HHDM or noncanonical reads. The page-table store reserves pending-release capacity before removing ownership, fails closed on reinsertion or capacity failure and deduplicates pending entries. APIC MMIO windows permit an absent memory-map MMIO hole but reject RAM or firmware-owned overlap. IDT gate installation and clearing are bounds-checked; scheduler slice storage is an atomic fixed array with a bounds guard. `SYS_ADD` is checked and PIDs stay below the syscall error range. The syscall entry stub clears DF before Rust; `preempt` validates saved CS/SS RPL 3 and user frame rules. Host Clippy passes for host, freestanding, block-test, exception-test and page-fault-test configurations. |
| PS/2 mouse and pointer path (2026-12-18; USB HID and device manager added later) | Implemented, host-tested and local QEMU/OVMF-tested; physically untested | `nova-input` adds PS/2 and IntelliMouse packet decoding (signed 9-bit movement, overflow flags, left/right/middle buttons, wheel), invalid-packet handling and a fixed `PointerQueue<64>`. `kernel/src/drivers/mouse.rs` initializes the i8042 auxiliary port, negotiates wheel reporting, claims vector `0x62` and ISA IRQ12 through the I/O APIC, forwards auxiliary bytes from the keyboard handler, and reports a missing mouse without blocking keyboard-only boot. `SYS_INPUT_POLL` (28) and `SYS_INPUT_STATUS` (29) extend ABI `0x0410` with versioned pointer/keyboard records and real readiness, checked against the single live owner PID. The neutral session owns the pointer queue, draws a software cursor and exits with status `42` on Ctrl+Alt+T; Terminal receives pointer ownership too. QEMU normal boot injects movement, left/right buttons, reverse movement and wheel, requiring ordered pointer events (`dx=40 dy=25 cursor=552,409`, both buttons, `dx=-25 dy=-15 cursor=527,394`, `wheel=-1`) and the cursor-owning session. Limits of this PS/2 milestone: PS/2 only, no hotplug/disconnect recovery after boot, no multi-client routing, no compositor. Later work added the xHCI USB HID driver with disconnect/re-attach, the device-manager service and the display/compositor service; the 2026-12-20 `usb` and `window` scenarios pass. See [PS2-MOUSE.md](documentation/input/PS2-MOUSE.md). |
| PS/2 keyboard input (Kernel v1) | Implemented, host-tested, QEMU-tested, CI-verified at `2d5f922`; physically untested | `nova-input` provides a PS/2 scan-code set 1 decoder (E0/E1/Pause sequences, modifiers, key-press/release events, unsupported-byte handling) and a fixed-capacity `KeyQueue`; 30 host tests. `kernel/src/drivers/keyboard.rs` initializes the i8042 controller, claims vector `0x61` with a dedicated IDT stub and `nova-irq` registration, routes ISA IRQ1 through I/O APIC GSI1, drains bounded bytes in the handler, decodes events and pushes them to a 64-entry queue. The QEMU harness sends `a`, `b` and `shift-x` through the monitor after `[INPUT] PS/2 keyboard ready.`; the kernel decoded eight IRQ-delivered events in order (A, B, Shift+X make/break) with zero unsupported bytes, zero overflows and all modifiers released in the required boot tests. The self-test runs near the end of boot, skips cleanly without injected input after a 2-second first-byte window, and teardown disables the keyboard port and restores the saved configuration with IRQ1 cleared; the route is released after the test. PS/2 set 1 only; no layout translation or typematic repeat. On the normal entry the route becomes a persistent service after the boot self-test: ordered modifier-aware events, bounded queue, kernel Ctrl+Alt+T and Ctrl+Alt+Q shortcut events, and blocking `SYS_KEY_READ` delivery to the single focus owner (neutral session or Terminal). Auxiliary-port bytes are forwarded to the PS/2 mouse driver; keyboard-only operation continues when no mouse is present. |
| Kernel logging core (Kernel v1) | Core implemented and host-tested; kernel sink wired at boot; QEMU-tested; CI-verified at `2d5f922`; physically untested | `nova-logging` supplies levels, filters, an inline bounded `LogBuffer`, a `Sink` contract and filtered record helpers; 23 host tests. `kernel/src/logging.rs` implements a COM1 sink and emits an INFO boot record (`[INFO] [BOOT] Kernel diagnostics channel active.`) while filtering a DEBUG record. QEMU normal boot passed with `[LOG] Kernel logging core active: emitted=1 filtered=1.` Existing boot diagnostics still call the serial helpers directly. |
| Input, logging, networking, audio, device manager, HAL and security crates | Implemented input, logging, security, networking, audio and device-manager crates; QEMU-verified through the runtime services | `crates/input`, `crates/logging` and `crates/security` contain tested implementations wired into the kernel as described above. `crates/security` provides the portable generation-tagged handle table, object types, rights masks and privilege-nonincreasing transfer policy used by the kernel capability layer. `crates/audio` provides host-testable WAV parsing/encoding, bounded conversion/mixing, audio policy and a synthetic HDA model; it performs no MMIO. The ring-3 audio service and kernel Intel HDA driver provide QEMU-verified playback (startup chime off by default). `crates/startup` provides the host-testable startup state, timing, failure, boot-attempt, chime-gating, mark and accessibility policy cores. `crates/networking` is used by the network service and supplies the DHCP, ARP, ICMP, DNS and UDP/TCP protocol code; IPv6/NDP/SLAAC is library-only and not implemented at runtime. |
| Native Terminal | Implemented, host-tested and QEMU/OVMF-tested; physically untested | `applications/terminal` is a static ring-3 ELF built by `kernel/build.rs` from the host-tested `crates/terminal` core. It launches full-screen only on explicit Ctrl+Alt+T request from the neutral session through the normal ELF loader, closes on Ctrl+Alt+Q, and returns to the neutral session. Ten commands (`about`, `clear`, `echo`, `help`, `history`, `memory`, `processes`, `system`, `uptime`, `version`) share one registry with parsing and Tab completion; the parser supports whitespace, quotes, escapes, limits, errors and bounded history. Rendering uses the Spleen 8x16 ASCII glyph table (BSD-2-Clause) with a dark NOVA palette, 128x48 grid and vertical insertion caret. ABI `0x0410` retains `SYS_SURFACE_INFO`, `SYS_SURFACE_PRESENT` and `SYS_KEY_READ` and adds read-only `SYS_SYSTEM_INFO`, `SYS_MEMORY_INFO`, `SYS_PROCESS_INFO` and `SYS_UPTIME_INFO`; Ctrl+Alt+T focuses the single instance. The four information commands show real bounded kernel data and print `unavailable` rather than zero when a source or flag is unavailable. QEMU normal entry injects commands, editing keys, invalid input and Ctrl+Alt+T and requires one PID/prompt; genuine captures: `media/screenshots/terminal/terminal-qemu-ovmf.png`, `media/screenshots/terminal/terminal-help-qemu-ovmf.png` and `media/screenshots/terminal/terminal-commands-qemu-ovmf.png` (QEMU/OVMF). Surface, keyboard and pointer input ownership are granted by the controlled kernel launch path and checked on every relevant syscall; a 43-check ring-3 probe covers malformed and unauthorized requests, and exit/fault lifecycle variants verify cleanup plus survivor scheduling. Limits: one keyboard queue, one pointer queue and one surface/input owner; a blocked keyboard read parks only that task while other ready tasks and the idle loop run; no `date`/`reboot`/`shutdown`, scrollback paging, caret blink, tabs, mouse editing, filesystem commands or desktop/compositor. |
| Neutral pre-desktop session (2026-12-18) | Implemented and local QEMU/OVMF-tested; physically untested | `services/session` is a freestanding ring-3 app started by the supervisor after startup. It renders the NOVA mark, live uptime, real keyboard/pointer readiness, shortcut help and a software pointer cursor on the 1024x768 surface. It contains no Terminal, taskbar, dock, launcher, panel, window or workspace UI. Ctrl+Alt+T exits status `42` for explicit Terminal handoff; Ctrl+Alt+Q closes Terminal and the supervisor restarts the session. Normal QEMU boot requires no automatic Terminal, the neutral session ready markers, pointer events, explicit Terminal launch, Terminal close and a second neutral session. See [PS2-MOUSE.md](documentation/input/PS2-MOUSE.md) and `media/screenshots/session/neutral-session.png`. |
| Startup overlay and packaged startup assets | Implemented, host-tested and QEMU/OVMF-tested; startup chime implemented in the audio service (off by default) | `startup/` is a ring-3 app launched by the supervisor that owns the display surface, renders real progress/READY stages, uses dirty-band updates for progress changes, holds the completed frame for about 1.0 s, exits cleanly and hands off to the neutral session. The completed screen is captured in `media/screenshots/boot/boot-normal.png` (8,028 bytes, SHA-256 `7f1ee39a86b94ce1372fcda98c43a450649bdd1724e35b89c7b5211c9b3107b0`). The ISO allowlist packages the original 2.0 s startup WAV and Spleen font BDF/LICENSE/AUTHORS; startup sound is disabled by default. When `/system/startup-sound` is enabled, the audio service plays the chime through Intel HDA (QEMU-verified, `frames=480000`); audible physical playback is not tested. |
| Desktop environment | Planned (display/compositor/window-management foundations exist) | The ring-3 display service, software compositor and window manager, shared-surface window objects and the two-window graphics test pass the `window` and `ui` acceptance scenarios; there is no desktop shell (taskbar, launcher, panels, workspaces), GPU acceleration, accessibility IPC or compositor crash recovery. |
| Physical hardware compatibility | Not verified | QEMU validation does not establish laptop hardware support. |

## Historical Kernel v1 integration and closeout (2026-12-15)

> Historical record only. The verification table and artifact values below
> describe the Kernel v1 closeout at `fa12b84`, not the current tree. See
> the top of this page and the
> [completion report](documentation/reports/KERNEL-COMPLETION-REPORT.md) for
> current evidence and the approved-scope classification.

Kernel v1 is committed on `main` at `2d5f922` (source `3e29367`) on top of
`4823a5d`. The closeout commits `93488a5` (kernel failure paths and ISO
provenance), `74d425a` (agent workflow, documentation and Markdown lint),
`c123799` and `fa12b84` (evidence reconciliation) follow it. All six GitHub
Actions jobs passed for `fa12b84` in run `49605510010` (run 182); later
reporting and ISO documentation are in `a834c4e` and the final evidence
commit. The baseline
`2d5f922` passed run `49580153245`.
The full scope, subsystem inventory, evidence categories and limitations are in
[documentation/reports/KERNEL-V1-READINESS.md](documentation/reports/KERNEL-V1-READINESS.md).

What changed:

- **Execution and security hardening:** checked `SYS_ADD` with error-range
  rejection, preserved registers across the syscall invoke, a `global_asm!`
  user-entry trampoline, contained-user-fault filtering, address-space
  validation (empty roots, intermediate USER/WRITABLE entries in lookup and
  mapping, LA57, shared APIC MMIO root entry), full frame-release attempts,
  TLB invalidation, IDT gate bounds and scheduler slice bounds. The syscall
  entry stub clears DF (`cld`) before Rust and both concurrent processes
  exercise a DF=1 `SYS_WRITE`; `preempt` checks saved CS/SS RPL 3, address-space
  slots are cleared before destroy, and cleanup attempts both processes.
- **Concurrent ring-3 preemption:** two independent user processes run
  concurrently under the local APIC timer with saved 22-word frames, CR3
  switching, exit-code collection and frame reclamation. The existing
  sequential process, isolation, switch, preemption and tick tests are kept.
- **Read-only FAT mount boundary:** `ReadOnlyFatMount` with eight
  generation-checked handles, validated opens, bounded reads, stale-handle
  rejection and no write path. The block-test entry exercises FAT12, FAT16 and
  FAT32 and the harness independently verifies checksums, counts and failures.
- **PS/2 keyboard driver:** i8042 initialization, IRQ1 routed through the I/O
  APIC to vector `0x61`, bounded handler drain, scan-code set 1 decode and a
  64-entry key queue. The QEMU harness injects `a`, `b` and `shift-x` through
  the monitor and checks the decoded sequence and counters.
- **Locked kernel heap:** interrupt-safe atomic guard and closure access, no
  aliasing mutable static reference, duplicate initialization rejection and
  marker-bitmap validation in `nova-memory`.
- **Logging core wired at boot:** `nova-logging` levels, filter, inline
  buffer and sink contract, with a COM1 sink emitting one INFO boot record and
  filtering DEBUG. Existing diagnostics remain direct serial writes.
- **Harness and markers:** `core/boot_markers.json` and `core/test_boot.py`
  require the concurrent, keyboard and logging evidence and verify keyboard
  injection, mount checksums/counters/failures and unchanged disposable images.
  The harness independently parses concurrent process creation PIDs, requires at
  least six preemptions, checks exit codes equal PID+10 and requires two
  `[USER] DF=1 test` outputs; CI also lints the block-test kernel feature.
- **Closeout hardening:** duplicate IRQ vector claims are rejected before the
  IDT or I/O APIC route is touched, with a QEMU regression marker; keyboard
  initialization restores the saved configuration after post-config failures;
  candidate manifests and boot evidence record `source_commit`/`source_dirty`,
  and promotion requires a clean matching `HEAD`.

Historical closeout verification on 2026-12-15 (not current tree evidence):

| Check | Result |
| --- | --- |
| Normal QEMU entry | Final clean pass on 2026-12-15: at least six user preemptions (exact count varies per run; see boot evidence), exit codes 24 and 25, two DF=1 `SYS_WRITE` outputs, keyboard sequence, logging records and the duplicate-vector-claim regression. |
| Block QEMU entry | Passed the FAT12/FAT16/FAT32 mount reads, failure and table-full checks and unchanged image hash on 2026-12-15. |
| Full six-entry `boot-test --all` | Passed on 2026-12-15 for clean candidate ISO: all six entries (normal, exception, page_fault, block, driver, dma) and `CONSOLIDATED BOOT SUITE PASSED`; keyboard IRQ decoding and the duplicate-vector-claim regression passed in all six entries. |
| Crate tests (historical closeout) | `nova-filesystem` 121, `nova-input` 30, `nova-logging` 23, `nova-memory` 251, `nova-syscall` 12, `nova-process` 20; full host workspace run 957 tests passed, plus host/freestanding Clippy, block-test feature Clippy, formatting, `nova verify`, Markdown lint and relative-link checks. |
| Candidate ISO (historical closeout) | `build/testing/nova-os-uefi-candidate.iso` from the clean 2026-12-15 closeout commit, with matching source metadata, not promoted. This table entry is historical; the current candidate and validation are in [EVIDENCE-INDEX](documentation/reports/EVIDENCE-INDEX.md). |
| Known-good ISO | Unchanged: 18,962,432 bytes, SHA-256 `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`. |
| Independent audit | Closeout audit completed with no critical/high findings; duplicate-vector-claim and keyboard post-config cleanup findings fixed, prior medium/low fixes retained, and residual low-risk limits documented. |
| CI verification (historical closeout) | Workflow `.github/workflows/rust-check.yml` runs six jobs. Recorded historical closeout run `49605510010` (run 182) at `fa12b84` passed Host checks (Windows/Linux/macOS), Consolidated QEMU boot validation (Windows/Linux), and advisory FreeBSD tooling. That historical run does not cover the completion pass; the historical completion-pass run for `6bc1900` is `49692611748`, with all six jobs successful. |

Current limits of the kernel work: QEMU only, no physical-hardware validation.
Per-task x87/SSE state is context-switched with eager `FXSAVE`/`FXRSTOR` and
QEMU-tested across preemption; bounded spawn/wait/yield and parent exit/fault
descendant cleanup are implemented and tested. The seven blocking memory and
lifecycle findings are fixed and locally verified. At the historical `6bc1900` pass, the clean candidate ISO had SHA-256
`b8a3b5f6...` and the six-job CI run `49692611748` passed for `6bc1900`; those
records do not describe the current `build/testing/` artifact. The uniprocessor
reference scope and deferred features used for that validation are in (see
[KERNEL-ARCHITECTURE-SCOPE](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md)
and [KERNEL-COMPLETION-REPORT](documentation/reports/KERNEL-COMPLETION-REPORT.md)).
Known gaps remain for NMI/DF/MCE delivery tests, OOM soak, keyboard fault
injection and sustained page-table corruption stress. One processor and no SMP
or IOMMU; no KPTI; no general VFS, file syscalls, writable filesystem or
disk-backed ELF load; mount reads have O(offset) I/O amplification and no
cache; keyboard support is PS/2 set 1 only; the logging channel is wired at
boot while existing diagnostics remain direct serial; physical hardware
validation is still outstanding.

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
At that milestone, no partition was mounted, no filesystem existed and no write
command existed; Kernel v1 later adds a read-only FAT mount boundary, still with
no write command. Physical hardware has not verified this change.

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
At that milestone, no partition was mounted, no filesystem existed and no write
command existed; Kernel v1 later adds a read-only FAT mount boundary, still with
no write command. Physical hardware has not verified this change. GitHub Actions run `49169246574`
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

The repository contains a Rust workspace with the kernel and 35 shared crates. Implemented and tested modules include the kernel, `boot-protocol`, `acpi`, `apic`, `irq`, `sched`, `cpu`, `memory`, `graphics`, `drivers`, `storage`, `logging`, `time`, `syscall`, `elf`, `input`, `process`, `filesystem` and `security`. `nova-audio` now provides host-testable WAV, mixer, policy and synthetic-HDA logic, and `nova-startup` provides host-testable startup policy; neither claims a hardware playback path. `nova-networking` remains a scaffold.

A workspace member or directory is not evidence that a subsystem is implemented. `nova-input` and `nova-logging` are implemented and wired into the kernel through the PS/2 keyboard driver and boot logging sink respectively; `nova-audio` is host-tested only and is not wired to real audio playback.

## K4 close-out

K4.12, K4.13, K4.14 and K4.15 are complete and QEMU-verified on 2026-12-12.
K4 is formally complete. The historical close-out record was removed from the
current documentation by owner decision on 2026-12-20 and remains in Git
history; current kernel status is in
[documentation/reports/KERNEL-COMPLETION-REPORT.md](documentation/reports/KERNEL-COMPLETION-REPORT.md).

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

Limits at K4 close-out: one processor, sequential user execution, kernel mapped
in every user space (no KPTI), no filesystem, no dynamic linking, no signals,
no demand paging, no SMP and no physical-hardware verification. Later work
added concurrent ring-3 preemption, per-task x87/SSE context, bounded
spawn/wait/yield, the read-only FAT mount boundary and allocator failure tests;
see the [kernel completion report](documentation/reports/KERNEL-COMPLETION-REPORT.md).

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

- Current known-good: `build/known good ISO/nova-os-uefi-working.iso`,
  18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
  It predates Phase 4 items 1 and 2.
- The new candidate was **not** promoted. Promotion was not run, so the
  known-good remains the earlier validated image.
- `build/testing/nova-os-uefi-previous.iso` and the prior known-good backup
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

- At this milestone: ring 0 only, with no user mode or privilege check.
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
- At this milestone no controller register is touched and interrupts remain disabled.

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
  no lock at that close-out (Kernel v1 adds an interrupt-safe lock).
  Early boot is single-core with interrupts disabled.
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

Preserve `build/` outputs between builds. Do not remove known-good images or firmware payloads as part of routine cleanup.

## Immediate engineering priorities

1. Keep Kernel v1 green: rerun the required checks for each new commit, preserve
   the known-good ISO, and keep the candidate ISO unpromoted until a separate
   promotion decision.
2. Run the [hardware validation checklist](documentation/hardware/HARDWARE-VALIDATION-CHECKLIST.md)
   on representative physical x86-64 machines; record firmware, CPU, APIC/IOAPIC,
   PS/2, ATA, media and framebuffer results.
3. Keep targeted failure-path tests green, retain the uniprocessor reference
   scope and deferred features recorded in the
   [architecture scope report](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md)
   and [kernel completion report](documentation/reports/KERNEL-COMPLETION-REPORT.md),
   and keep the recorded clean-commit candidate and CI evidence current.
   Known residual gaps remain for NMI/DF/MCE delivery tests,
   OOM soak, keyboard fault injection and sustained page-table corruption
   stress; design per-CPU state before SMP.
4. Extend the read-only FAT mount toward a general VFS and file syscalls, then
   disk-backed ELF loading and a writable filesystem only after corruption and
   power-loss behavior are defined.
5. Keep networking, audio, pointer input, GPU acceleration and desktop work
   outside Kernel v1 until the validated hardware and driver model exists.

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

Update implementation claims only from code and test evidence. Do not describe unverified or uncommitted work as merged, verified, CI-verified or released.

[Back to top](#nova-os-project-status)
