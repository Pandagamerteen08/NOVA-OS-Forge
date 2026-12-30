# Changelog

<!-- markdownlint-disable MD024 -->

This is a rolling changelog. It describes the latest meaningful project state.
When a new meaningful update replaces this one, the older entry can be
overwritten. Git commits, pull requests and tags keep the historical record; a
date is not used as a cumulative release history.

## Current state (2026-12-30, acceptance harness hardening, logging shutdown wait and install rerun)

### Hardened harness, deterministic logging wait and clean install rerun

- **Logging shutdown wait fixed:** `core/runtime_acceptance.py` no longer stops QEMU after a fixed 1.5 s/3.0 s sleep in `scenario_logging`. `_wait_runtime_log_session_record` waits up to 60 s for the live FAT image to show one more `session/runtime.log*` file after rotation and the active `session/runtime.log` record `Neutral session started`, retrying transient reads of the live image. The `logging` scenario passed on candidate `8318696b...` with this wait, including a final rerun after the audit fixes (`round2/acceptance-8318696b-logging-shutdown-fix-final.log`, exit 0, `ok: true`, `iso_sha256` matches, 4 boots, 16 extracted rotated files).
- **QEMU early exit and install diagnostics:** `QemuRun.wait` and `wait_count` now detect a QEMU process that exits before the required markers and fail fast with the exit code, serial tail and QEMU diagnostics instead of waiting for the marker timeout. `scenario_install` tracks the active phase and QEMU, and on failure writes `install-failure-report.txt` to the report directory (phase, error, QEMU exit code, serial tail, QEMU diagnostics and target-disk inspection) before cleanup deletes the disks.
- **Harness tests:** `core/test_runtime_acceptance.py` adds 11 host tests for the logging record wait (first boot, rotated boot, transient read errors, non-I/O error propagation, timeout), QEMU early-exit detection in `wait`/`wait_count`, marker return before exit, and the install failure report with full serial/stdout/stderr copies; 11/11 pass. Full Python suite: `python -m unittest discover -s core -p 'test_*.py'` PASS, 185 tests, 1 skipped (`round2/python-tests-harness-fix.log`). `python core/cli.py verify` PASS (`round2/verify-harness-fix.log`) and `python core/cli.py links` PASS (`round2/links-harness-fix.log`).
- **Install rerun alone (candidate `8318696b...`, built from `99c7d39`):** PASS with the hardened harness (`ok: true`, all checks PASS, `iso_sha256` matches; log `round2/acceptance-8318696b-install-alone.log`, ran 09:06-09:54; serial logs `round2/acceptance-8318696b/install-installer.log`, `install-first-run.log`, `install-second-boot.log`). The installer serial log contains `[INSTALLER] write completed`, `[INSTALLER] verified files=40` and `[INSTALLER] verified`. No other QEMU ran during the install.
- **Default-timeout boot suite rerun alone:** `python core/cli.py boot-test --all --report-dir .../boot-suite-default-alone` PASS, exit 0, `NOVA BOOT SUITE PASSED`, all eight tests passed at the default 180 s timeout (`round2/boot-suite-default-alone.log`; serial logs in `round2/boot-suite-default-alone/`). This supersedes the earlier three local default-180 s timeouts on this candidate. The rerun rewrote `build/testing/nova-os-uefi-candidate.validation.json` with `source_commit: 3875e1e` and `source_dirty: true` (the harness and documentation edits were uncommitted during the run) and all eight tests `passed`; the candidate ISO remains 21,975,040 bytes, SHA-256 `8318696b4843eb1f13d588b0268ac3db11f269547bcdba05131ce2767abd49b8`, and the manifest still names `99c7d39` with `source_dirty: false`.
- **Local build:** `python core/cli.py build` is **NOT RUN** for this host-side harness change because a local build would rebuild and replace the candidate ISO; CI runs `python core/cli.py build` and `python core/cli.py boot-test --all` on the pushed commit. The local `boot-test --all` rerun above used the unchanged candidate ISO.
- **Remaining gate scope:** the candidate is unchanged and **unpromoted** (the harness and documentation changes are host-side and are not in the ISO). The pre-desktop gate remains unmet: FS-2 exFAT runtime/mount (library exists, disabled in the format registry), NTFS/ext, D-144 VirtIO block/AHCI/NVMe/USB mass storage, package install/remove/update/rollback transactions, a separately bootable recovery environment, production signing-key separation and revocation, and accessibility/TTS/high contrast/scaling and localization are not implemented at runtime. Residual limits: synchronous IPC clients outside the runtime-log and registry paths still treat `STATUS_BUSY` as a plain error; physical hardware is **NOT RUN**; the macOS job for `99c7d39` remains cancelled (not a pass). CI for this harness and documentation commit is checked after push.

## Prior state (2026-12-30, runtime logging STATUS_BUSY follow-up, audit and final candidate; superseded by the harness hardening record above)

### Setup/Terminal BUSY retry, audit follow-up and final candidate

- **Earlier fix retained in the candidate (`de50572`):** the `ui` runtime scenario failed once on candidate `92fb326d...` because the Package Manager's first record (`Starting NOVA Package Manager application`) was missing while the serial log showed the app executed the log call. The preserved failed-run disk (`D:/Nova OS logs/nova-acceptance-tozp_s7j/ui.img`) shows the component file starts at sequence 34; sequence 33 belongs to the supervisor record written at the same moment, so the service never received the Package Manager record. The logging endpoint is a synchronous copy-through IPC endpoint with one pending-sender slot: a concurrent call returns `STATUS_BUSY` from the kernel without delivery (`kernel/src/ipc.rs`, `block_or_deliver_sender`). The runtime-log and registry clients treated that status as a lost record. The preserved disk cannot distinguish a dropped logging call from a failed registry lookup; the fix covers both paths. `de50572` adds `nova_syscall::ipc_call_retry_busy` and `should_retry_ipc_busy`: a bounded yield/retry loop for `STATUS_BUSY` only (200 retries). Other statuses, including `STATUS_TIMEOUT`, are never retried so a delivered call cannot be duplicated. The helper is used by the shared application logging and registry client (`applications/pre-desktop-common.rs`), Terminal's logging and registry client (`applications/terminal/src/main.rs`), the supervisor logging helper (`services/supervisor/src/main.rs`) and the service runtime-log helper (`services/service-manager/src/common.rs`); the registry endpoint-resolution retry bound was raised from 8 to 64 attempts. Host tests in `nova-syscall` cover the retry policy and loop; the `storage_write` boot fixture requires `[STORAGE-WRITE] queued ipc call-busy=pass` and `[STORAGE-WRITE] queued ipc call-retry=pass`.
- **Follow-up fix (`99c7d39`):** the audit recorded below found that the first-run setup service still dropped runtime-log records on `STATUS_BUSY`, and that the setup and Terminal early log-endpoint resolution loops were shorter than the supervisor's. Commit `99c7d39` uses `nova_syscall::ipc_call_retry_busy` for the setup registry call and `runtime_log_setup` (`services/setup/src/main.rs`) and raises the endpoint-resolution loops in `services/setup/src/main.rs` and `applications/terminal/src/main.rs` (`runtime_log_terminal`) to 64 attempts.
- **Audit (2026-12-30 follow-up):** one read-only audit inspected `d22b720`, the evidence and the candidate. Findings: the setup service dropped runtime-log records on `STATUS_BUSY` and the setup/Terminal endpoint-resolution retries were too short (fixed in `99c7d39`); documentation still described candidate `34e8ef39` from `de50572` and the older CI state (fixed in this documentation commit); temporary build and work directories and the logs directory exceeded the storage limits during evidence collection (cleaned before the final report); synchronous IPC callers outside the runtime-log and registry paths still treat `STATUS_BUSY` as a plain error (recorded as a residual limit, not changed).
- **Host validation (`99c7d39`):** PASS — `cargo fmt --all -- --check`; `cargo test --workspace --exclude nova-kernel` (2,093 passed in 70 test suites, 0 failed, 0 ignored); host Clippy (`cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings`); freestanding check and Clippy (`cargo check --workspace --target x86_64-unknown-none`, `cargo clippy --workspace --target x86_64-unknown-none -- -D warnings`); Clippy for `block-test`, `exception-test`, `page-fault-test`, `storage-probe-test` and `storage-write-test` on `x86_64-unknown-none`; `python core/cli.py verify`; `python core/cli.py links`; `python -m unittest discover -s core -p 'test_*.py'` (174 tests, 1 skipped); `python core/cli.py build`. Logs are under `D:/Nova OS logs/ui-logging-fix-20261229/round2/`.
- **Candidate (built from clean `99c7d39`):** `build/testing/nova-os-uefi-candidate.iso` is 21,975,040 bytes with SHA-256 `8318696b4843eb1f13d588b0268ac3db11f269547bcdba05131ce2767abd49b8`; the manifest, checksum and validation record name commit `99c7d397d2bca9c170b180f435f374c49924b4f3` with `source_dirty: false`; the validation record marks all eight boot tests `passed`. The candidate is **unpromoted**.
- **Boot suite:** `python core/cli.py boot-test --all --timeout 300 --report-dir ...` passed all eight tests (`NOVA BOOT SUITE PASSED`, exit 0; `round2/boot-suite-300.log`); the `storage_write` boot1 serial log contains `[STORAGE-WRITE] queued ipc call-busy=pass` and `[STORAGE-WRITE] queued ipc call-retry=pass` (`boot-suite-300-reports/storage-write-boot1-storage-write-boot1-serial.log`). Three local runs with the default 180 s timeout failed only the `storage_write` boot1: the serial log stopped after `[STORAGE-WRITE] enumerate mounted=2 rw=2 partitions=6` and the probe markers were missing (`round2/boot-suite.log`, `boot-suite-rerun.log`, `boot-suite-run3.log`). A standalone `python core/cli.py boot-test --storage-write-test` passed twice (`round2/boot-storage-write-rerun.log`, `round2/storage-write-timed.log`). The GitHub Actions QEMU jobs for `99c7d39` passed at the default timeout on Linux and Windows (run `52640324583`). The local default-timeout runs are **FAIL** timeouts and are not reported as passes.
- **Runtime acceptance:** on this exact ISO, `ui` three consecutive runs, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network` and `boot-switch` (clean rerun) PASS (`ok: true`, `iso_sha256` matches in every report); `logging` passed a clean rerun after one failure; `install` did **not** complete (recorded as **FAIL** for this candidate): the first attempt ended without a report (its process was gone after the previous tool turn ended), and the second attempt timed out after 4500 s waiting for `[INSTALLER] write completed` and `[INSTALLER] verified` (`acceptance-8318696b-install-rerun.log`, exit 1). Its serial log stopped at `[INSTALLER] write started payload_files=40`; the QEMU process exited before the completion markers with an empty stderr log, while the target disk held `/system/install-state` (`complete`) and the inspected installed files (`limine.conf`, `setup.nexe`, `terminal.nexe`, both kernel copies). The cause of the QEMU exit is not established. The inspected target disk was removed by the scenario timeout cleanup, so no inspection artifact is retained. `install` was PASS on the prior candidate `34e8ef39...`. Reports and serial logs are under `D:/Nova OS logs/ui-logging-fix-20261229/round2/acceptance-8318696b/`.
- **`logging` failure and rerun:** the first `logging` run failed with `session log does not contain the neutral session record`. Boot 4 printed `[SESSION] Neutral session ready` and no `[RUNTIME-LOG] persistence failed` or `failed component=` marker; its extracted session directory had rotated `.1`–`.3` files holding the record and a zero-byte active `runtime.log`, which shows the logging service had accepted the record and started the append (file creation and rotation) when the harness stopped QEMU 1.5 s after the ready line. The fixed shutdown wait can cut off the final emulated-ATA append under host load; this is a harness timing limit, not a dropped `STATUS_BUSY` call. The failed run's serial logs were replaced by the rerun; `acceptance-8318696b-logging.log` keeps the failure line and `acceptance-8318696b-logging-rerun.log` the passing report.
- **`boot-switch` failure and rerun:** the first `boot-switch` run overlapped the installer payload write and failed before any update result: the booted kernel self-test reported `Observed scheduler rate: 46 Hz`, `Scheduler tick window FAILED` and `[BOOT] FAILED at scheduler: scheduler self-test failed` (`acceptance-8318696b-boot-switch-first-failure.log`). A clean rerun with no other QEMU active passed all checks (`ok: true`, `iso_sha256` matches; `acceptance-8318696b-boot-switch-rerun.log`, exit 0).
- **CI:** GitHub Actions run `52640324583` for `99c7d39`: Host checks (ubuntu-latest), Host checks (windows-latest), Consolidated QEMU boot validation (Linux), Consolidated QEMU boot validation (Windows) and FreeBSD tooling check succeeded; Host checks (macos-latest) was cancelled by GitHub Actions after about 15 minutes and is not a pass, so the workflow conclusion is failure. Docs run `52638724689` for `d22b720` has the same five-success-and-cancelled-macOS pattern; the badge refresh run `52640328682` for `99c7d39` succeeded, and the later badge-only commits change only `assets/badges/`. The candidate is **unpromoted**; physical hardware is **NOT RUN**. The pre-desktop gate remains unmet (FS-2/exFAT runtime, NTFS/ext, D-144 VirtIO block/AHCI/NVMe/USB mass storage, package transactions, accessibility/TTS, localization, separately bootable recovery, production signing-key separation).

## Prior state (2026-12-29, runtime logging STATUS_BUSY fix)

### Runtime logging concurrency fix and candidate rebuild

- **Observed failure and root cause:** the `ui` runtime scenario failed once on candidate `92fb326d...` because the Package Manager's first record (`Starting NOVA Package Manager application`) was missing while the serial log showed the app executed the log call. The preserved failed-run disk (`D:/Nova OS logs/nova-acceptance-tozp_s7j/ui.img`) shows the component file starts at sequence 34; sequence 33 belongs to the supervisor record written at the same moment, so the service never received the Package Manager record. The logging endpoint is a synchronous copy-through IPC endpoint with one pending-sender slot: a concurrent call returns `STATUS_BUSY` from the kernel without delivery (`kernel/src/ipc.rs`, `block_or_deliver_sender`). The runtime-log and registry clients treated that status as a lost record.
- **Fix (`de50572`):** `nova_syscall::ipc_call_retry_busy` and `should_retry_ipc_busy` add a bounded yield/retry loop for `STATUS_BUSY` only (200 retries). Other statuses, including `STATUS_TIMEOUT`, are never retried so a delivered call cannot be duplicated. The helper is used by the shared application logging and registry client (`applications/pre-desktop-common.rs`), Terminal's logging and registry client (`applications/terminal/src/main.rs`), the supervisor logging helper (`services/supervisor/src/main.rs`) and the service runtime-log helper (`services/service-manager/src/common.rs`). The registry endpoint-resolution retry bound was raised from 8 to 64 attempts.
- **Regression tests:** host tests in `nova-syscall` cover the retry policy (retry only `STATUS_BUSY`, stop at the limit, never retry `STATUS_TIMEOUT` or other statuses) and the retry loop (two `STATUS_BUSY` results then success; limit exhaustion; single attempt for timeout). The `storage_write` boot fixture now also checks the kernel contract deterministically: while the helper call occupies the endpoint, a concurrent probe call reports `STATUS_BUSY` without delivery (`[STORAGE-WRITE] queued ipc call-busy=pass`), and after the receiver drains the slot the retried call no longer reports `STATUS_BUSY` (`[STORAGE-WRITE] queued ipc call-retry=pass`); `core/test_boot.py` requires both markers.
- **Host validation (`de50572`):** PASS — 2,093 workspace tests across 70 test suites (`cargo test --workspace --exclude nova-kernel`), host Clippy, freestanding Clippy, all five kernel-feature Clippy configurations, `cargo fmt --all -- --check`, 174 Python tests (1 skipped), `nova verify`, `nova links`; logs under `D:/Nova OS logs/ui-logging-fix-20261229/`.
- **Candidate (built from clean `de50572`):** `build/testing/nova-os-uefi-candidate.iso` is 21,975,040 bytes with SHA-256 `34e8ef39344a4d5a6bca19ca585478fd7b2258b0a097aaf4546fb8678f1cbe1e`; the manifest, checksum and validation record name commit `de5057218c1c374efd104361e0887e9d661db9c2` with `source_dirty: false`. It passed all eight boot tests (`NOVA BOOT SUITE PASSED`, `boot-suite-de50572.log`). Runtime acceptance on this exact ISO: `ui` three consecutive runs PASS, `logging`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch` PASS; `install` PASS (`ok: true`, every check PASS, iso_sha256 matches; started 17:41, completed 18:36). Logs are under `D:/Nova OS logs/ui-logging-fix-20261229/`. The prior candidate `92fb326d...` is archived under `old-candidates/` in that directory. The candidate is **unpromoted**.
- **CI:** GitHub Actions run `52619506721` for `de50572`: Host checks Ubuntu, Host checks Windows, Consolidated QEMU boot validation Linux, Consolidated QEMU boot validation Windows and FreeBSD tooling check succeeded; Host checks macOS was cancelled by GitHub Actions and is not a pass. The candidate is **unpromoted**; physical hardware is **NOT RUN**. The pre-desktop gate remains unmet (FS-2/exFAT runtime, NTFS/ext, D-144 VirtIO block/AHCI/NVMe/USB mass storage, package transactions, accessibility/TTS, localization, separately bootable recovery, production signing-key separation).

## Prior state (2026-12-28, IPC gate, candidate rebuild and FS-2 first stage)

### Kernel-observable queued-IPC gate, exFAT first stage and clean candidate

- **I-1 closed in `07e4c1b`, fixture hardened after:** queued IPC messages now carry the sender's current authority. `nova_security::principal::delivery_identity` is called at delivery in `kernel/src/ipc.rs::delivery_sender_identity`, so a principal revoked, rebound or lowered while a message was queued is delivered with its current fields (a revoked user arrives as `Unauthenticated` with PID and instance preserved); a missing principal, invalid record or reused process instance fails closed with `STATUS_PEER_DEAD`. Every queued handle transfer is revalidated against the sender's live handle table before a reply object or receiver handle is installed; a closed, revoked or replaced source fails closed with `STATUS_STALE_HANDLE` and installs nothing. Host tests in `nova-security` cover the delivery identity policy and the new portable `delivery_transfer` stale or replaced-object policy. A test-only helper service (`SERVICE_ID_IPC_QUEUE_PROBE` `0xF001`, `tests/probes/ipc-queue-probe`) started by the `storage_write` probe binds itself as a standard user, sends a bootstrap message, then queues a call with a transferred endpoint. The probe no longer uses scheduler yields to order the test: it polls the endpoint with short empty sends; `STATUS_TIMEOUT` means the probe held the pending-sender slot and removed it again (the probe then yields once for fairness), and `STATUS_BUSY` proves the helper's call is queued in the kernel before revocation. The helper retries its call on `STATUS_BUSY` if a probe send won the slot first. After revocation the probe receives the call and the boot fixture (`core/test_boot.py`) requires `[STORAGE-WRITE] queued ipc gate=busy`, `[STORAGE-WRITE] queued ipc revocation=pass identity=unauthenticated transfer=pass generation=advanced` and the honest delivery-rejection label above. The two kernel-side rejection paths (`STATUS_PEER_DEAD`, `STATUS_STALE_HANDLE`) remain defense-in-depth: a sender blocked in the rendezvous call cannot close handles or exit before delivery, so the QEMU fixture does not reach them. The fixture now prints the honest label `[STORAGE-WRITE] queued ipc delivery-rejections=defense-in-depth policy-tested peer-dead,stale-handle runtime=not-exercised`; the kernel and policy comments say the same.
- **FS-2 first stage (exFAT design and bounded library):** `documentation/filesystems/EXFAT-DESIGN.md` records the on-disk mapping, limits, write ordering and remaining FS-2 work. `crates/storage/src/exfat.rs` adds pure boot-sector parsing and geometry validation plus main/backup boot-region checksum helpers and a partition-scoped `validate`; `crates/filesystem/src/exfat.rs` adds a bounded reader/writer: mount validates both boot regions, both checksums, one FAT, clean flags, the root chain, allocation bitmap and up-case entries and entry-set checksums; lookup, list and read cover ASCII names and FAT-chain or `NoFatChain` files; `create_file` writes up to 64 KiB in one contiguous cluster run with ordered data, bitmap and directory flushes. It is not wired to the storage service and has no format, overwrite, delete, rename, subdirectory, Unicode-name, fsck, QEMU or power-loss evidence. The format registry records exFAT as `Validated` with `enabled = false`, so runtime detection still reports it disabled and never mounts or writes it. Host tests: 5 in `nova-storage` and 8 in `nova-filesystem` cover valid geometry, malformed boot fields, both boot-region checksums through a partition view, backup mismatch, dirty/media-failure refusal, corrupt metadata/chains, a FAT-chained multi-cluster read, 4096-byte sectors and clusters, directory-full refusal, name and size bounds, non-contiguous allocation refusal and flush-failure propagation.
- **Retry-policy host tests:** `crates/service-manager/src/discovery.rs` owns `DiscoveryRetry` (`MAX_DISCOVERY_RETRIES=64`, 15 s window, 16 clockless retries, 64-yield strides; the clockless bound grants 16 retries instead of the previous 15) with five host tests; `find_writable_volume` uses it and the seven services that share `common.rs` link `nova_service_manager` in `kernel/build.rs`.
- **Documentation follow-ups:** `documentation/storage/STORAGE-ARCHITECTURE.md` alt text corrected; `.github/pull_request_template.md` wording fixed; `AGENTS.md`, `SECURITY-BASELINE.md`, `SYSCALL-ENTRY.md`, `PROCESS-MODEL.md`, `FS-1-ACCEPTANCE-REPORT.md`, `TESTING-STRATEGY.md`, `HARDWARE-VALIDATION-CHECKLIST.md`, `PRE-DESKTOP-MILESTONE-PLAN.md`, `ROADMAP.md`, `EVIDENCE-INDEX.md` and `PROJECT-STATUS.md` record the closure.
- **Host validation (commit `07e4c1b`):** PASS — 2,076 workspace tests across 70 test suites (`nova-security` 54, `nova-service-manager` 55), 11 devtools tests, 174 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify` (125 Markdown files), `nova links`, Markdown lint (125 files) and `git diff --check`; logs under `D:/Nova OS logs/ipc-i1-20261227/verify/`.
- **Candidate (built from `07e4c1b`):** `build/testing/nova-os-uefi-candidate.iso` is 21,901,312 bytes with SHA-256 `bebbec0cf5f0c0f7ed0ac336633591f33c4ea3dcc9d466c65bc0ee34a7f57069`, built from commit `07e4c1b067cbe402ae559eec66479deef3d2e8bc` with `source_dirty: false`; its manifest and checksum agree. It passed all eight boot tests at the default 180 s timeout (`boot-suite.log`, `boot-all-report/`; exit 0). The validation record written by that run names `source_commit: 07e4c1b` but `source_dirty: true` because two documentation files (`ROADMAP.md`, `PRE-DESKTOP-MILESTONE-PLAN.md`) were uncommitted while the suite ran; the ISO, manifest and checksum were built from the clean commit and the dirty files are documentation only. Runtime acceptance on this exact ISO was started after the boot suite; its per-scenario outcome is in `D:/Nova OS logs/ipc-i1-20261227/runtime-summary.txt` (not complete at the time of this record). The candidate is **unpromoted**. The prior candidate `76b390a220a7284ed65c59c827c7a0275852644031181f3579937250d715318e` (21,870,592 bytes, built from `0cd8bad`) is preserved as `nova-os-uefi-previous.iso` with its record.
- **Audit (2026-12-27 follow-up):** one read-only audit inspected `5bdd765..07e4c1b`, the evidence and the candidate. It found no Critical or High finding. Its follow-ups recorded here are the validation-record dirty flag, the helper-call timing assumption, the untested defense-in-depth error paths, the FS-1 report Delivery bullet (updated), the clockless retry count change and the shared-policy link footprint.
- **CI, promotion and hardware:** GitHub Actions run `52184613560` for `07e4c1b` completed with success in all six jobs. This documentation follow-up is CI-tracked separately in GitHub Actions. The candidate is **unpromoted**; physical hardware is **NOT RUN**. The pre-desktop gate remains unmet (FS-2/exFAT, D-144 VirtIO block/AHCI/NVMe/USB mass storage, package transactions, accessibility/TTS, localization, separately bootable recovery, production signing-key separation).

## Prior state (2026-12-27, earlier final validation record)

### Pre-desktop follow-ups, full validation and clean candidate (pushed and CI-verified, D-149)

- **Final candidate (built from `0cd8bad`):** `build/testing/nova-os-uefi-candidate.iso` is 21,870,592 bytes with SHA-256 `76b390a220a7284ed65c59c827c7a0275852644031181f3579937250d715318e`, built from commit `0cd8badf0967a80aa97c3ed6ab19f6ba3bbf6c62` with `source_dirty: false`; manifest, checksum and validation record agree. It passed all eight boot tests at the default 180 s timeout (`boot-suite-final-76b390a2.log`) and all eleven runtime acceptance scenarios on this ISO (`acceptance-76b390a2-*.log`; `install` `ok: true`, all checks `PASS`, `iso_sha256` matches, run alone). GitHub Actions run `52147126646` for `0cd8bad` passed all six jobs: Host checks (ubuntu-latest, macos-latest, windows-latest), Consolidated QEMU boot validation (Windows, Linux) and FreeBSD tooling check. The earlier candidate `008f84a4...` built from `a4e6d0e` is preserved as `nova-os-uefi-previous.iso` with its validation record and also passed the eight boot tests and eleven runtime scenarios.
- **Code fixes on `main`:** `bcee31b` closes L-9 (explicit close of the last `IdentityAuthority` handle now revokes every live `User` principal; `storage_write` requires `[IDENTITY] revoked live user principals after authority handle close: 1` and `[STORAGE-WRITE] authority handle close revoke=pass`) and I-2 (the service-manager closes all transferred registry handles on every reply and exit path, including one-way and oversized requests, with five unit tests in `crates/service-manager/src/handles.rs`), and aligns the pre-desktop documentation. `5f0319a` closes the remaining I-2 exit paths and corrects status claims. `a4e6d0e` wraps `find_writable_volume` in a bounded 15 s / 64-retry loop for transient `STATUS_BUSY`/`STATUS_STATE`/`STATUS_TIMEOUT` storage discovery, fixing the startup race that made `boot-switch` fail on the earlier candidate.
- **Prior clean candidate (`a4e6d0e`, preserved as `nova-os-uefi-previous.iso`):** `008f84a4fd685c9a65b7b3ebf564d12da65a4399ecec5f02672805cbf41d194f`, 21,870,592 bytes, built from `a4e6d0ec5dc5fb0a2c0ab6ac85a6f0da85317cae` with `source_dirty: false`; its manifest, checksum and validation record agree. It passed all eight sequential QEMU/OVMF boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`). The first suite run's `storage_write` boot1 hit the 180 s timeout while the host was loaded (boot2 and the fault boot passed); a clean rerun passed all eight at the default 180 s timeout. It passed all eleven runtime acceptance scenarios (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`; all exit 0; `install` `ok: true` and all checks `PASS` with the candidate SHA-256; host validation overlapped only the final minutes of the install read-back phase). Host checks passed: 2,068 workspace tests across 70 suites, 11 devtools tests, 174 Python tests (1 skipped), formatting, host/freestanding and all five kernel-feature Clippy configurations, `nova verify`, `nova links`, 32 badges, Markdown lint (125 files) and `git diff --check`. Logs are under `D:/Nova OS logs/final-evidence-predesktop-20261227` (`boot-suite-final-008f84a4-rerun.log`, `acceptance-final-*.log`, `host-final-008f84a4/`).
- **Independent audit:** A single read-only audit of `d3ff785..a4e6d0e` and the recorded evidence found no open Critical or High finding. Its Medium documentation findings (queued-IPC revocation window in current-state and security documents, exact candidate provenance, honest timeout/overlap notes) are applied in the following documentation commit. Residual open items: queued-IPC revocation window (I-1: an already queued in-flight message keeps its send-time identity and is not re-authorized at delivery), no deterministic unit test for the `find_writable_volume` retry bounds, README static-badge alt text and pull-request template wording.
- **CI, promotion and hardware:** GitHub Actions run `52147126646` for `0cd8bad` passed all six jobs (Host checks Ubuntu/macOS/Windows, Consolidated QEMU boot validation Windows/Linux, FreeBSD tooling check). The later badge-only `[skip ci]` commits `6ef40f2`, `e405916` and `7523f19` change only `assets/badges/data.json` and `assets/badges/generated/repo-last-commit.svg`; badge runs `52147176727` and `52147978035` succeeded (`52147131029` cancelled). This final documentation follow-up is CI-tracked in GitHub Actions. The candidate is **unpromoted**; physical hardware is **NOT RUN**. The pre-desktop gate remains unmet (FS-2/exFAT, D-144 VirtIO block/AHCI/NVMe/USB mass storage, package transactions, accessibility/TTS, localization, separately bootable recovery, production signing-key separation, queued-IPC revocation).

## Current state (2026-12-26)

NOVA OS is an experimental, pre-1.0 x86-64 operating system. It is **not** a
usable general-purpose OS. Physical-hardware verification is outstanding.

### FS-1 pre-commit review, candidate rebuild and commit (2026-12-26, committed on main under D-148)

- **Independent change-set review:** Six independent read-only reviewers
  reviewed the full uncommitted FS-1 change set (identity/principals/syscall
  ABI, filesystem authorization, filesystem implementation, kernel/service
  integration, tests/QEMU evidence/CI, documentation/scope). Fixed findings:
  Medium M-C — rebinding a live `User` target now lowers every other live
  `User` principal of the target's previous session generation to
  `Unauthenticated` with PID and instance kept, with host test
  `rebinding_a_user_parent_lowers_previous_generation_children`; High H-1 — the
  boot harness default timeout is 180 s in `core/test_boot.py` and
  `scripts/windows/Test-NOVA.ps1` so the `storage_write` boot fits the CI boot
  jobs; Low L-5 — `write_denial_status` keeps the precise refusal or mode
  status for a read-only grant on a volume that cannot accept writes; Low L-7 —
  documentation drift in syscall/process/storage/security/testing/hardware/
  evidence/decision documents and this report; Low L-8 — `core/runtime_logs.py`
  selects the FAT layout from `BPB_FATSz16` like the Rust parser, with new test
  `test_fat16_extended_boot_parameters_are_not_read_as_fat32_geometry`. Low L-9
  (explicit early close of the last `IdentityAuthority` handle does not trigger
  the fail-closed revocation) is recorded as an accepted Low, and Informational
  I-2 (pre-existing service-manager transferred-handle retention on early
  malformed returns) is recorded as a follow-up. The Low L-6 FAT32 writable
  mount refusal classification stays `UNSUPPORTED_FEATURE` for every fallback:
  the storage-probe fixture covers a valid FAT32 volume with FAT mirroring
  disabled, so a trial classification change was reverted after the rebuilt
  candidate failed `storage_probe` (`partition position=4 ... refusal=14`).
- **Owner authorization:** Decision D-148 records the 2026-12-26 owner
  authorization for the reviewed FS-1 commit on `main` and a normal push.
  Promotion, FS-2 and unrelated work stay unauthorized; D-147 is clarified as
  "not authorized at closeout".
- **Validation on the rebuilt tree `d51b31d9048b677953151c7c81380d4352c66884`
  (`source_dirty: true`):** Host checks passed (`commit-host-checks.log`, exit
  0): 70 test suites (35 unit-test binaries and 35 doc-test suites) with 2,063
  tests passed and 0 failed, 11 devtools tests, 174 Python tooling tests (1
  skipped), formatting, host/freestanding and all five kernel-feature Clippy
  configurations, whitespace. Candidate ISO
  `build/testing/nova-os-uefi-candidate.iso` is 21,164,032 bytes with SHA-256
  `36c4506d798112b308db2111462b8735fdcde509e040f69f26b1ec41d3fd9782` and passed
  the full eight-test boot suite with the default 180 s timeout
  (`commit-boot-suite`; validation record all eight `passed`): `storage_probe`
  reported `volumes=5 dirs=4 reads=10 negative=30` and
  `partitions=8 mounted=5 unrecognized=2 slot_limit=1`; `storage_write`
  reported the legacy `volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2
  faults=0 negatives=22` summary, identity `negatives=38 principal_revoke=pass`,
  the accounts runtime fixture, `[IDENTITY] revoked live user principals after
  authority exit: 1`, `[STORAGE] reaped dead owner handles: 1`, `STATS
  stack=51856 stack_limit=81920 samples=11975 static=43568 static_limit=65536
  cache=0 open_files=4 open_dirs=2 reply=7200 partitions=6 volumes=2`, reboot
  persistence `REBOOT volumes=2 files=2 bytes=73024`, and fault boot
  `retained=2 mounted=2 dirty=2`, `failed_mutations=2 failed_flushes=4
  refused_unmounts=3 negatives=10`. All eleven runtime acceptance scenarios
  passed (`commit-acceptance-<scenario>.log`, exit 0 each). The prior candidate
  `fc8ef656...` is preserved under
  `D:\Nova OS logs\final-evidence-identity\prior-candidate-fc8ef656\`; the
  attempt-1 rebuild `d6f3baab...` (`nova-os-uefi-previous.iso`) is not a
  validated candidate. CI was **NOT RUN** for that uncommitted tree at
  authoring; the committed FS-1 tree at `f1471a05` later passed GitHub Actions
  run `52036619416` with all six jobs successful, and the following badge-only
  `[skip ci]` commits (`5b00cc0`, `b630667`, `d3ff785`) touch only
  `assets/badges/`. Physical hardware is **NOT RUN**; the candidate is
  unpromoted.

### FS-1 owner closeout (2026-12-26, documentation-only, uncommitted)

- **Owner decisions approved:** (1) the no-OS-wide-login-gate design is retained; unauthenticated applications may use ordinary, non-security Settings operations (`OP_GET`, `OP_SET`, `OP_STATUS`) while security-sensitive operations remain protected, and per-application session binding is a separate future item; (2) the fixed five-slot legacy `VOLUMES`/`VOLUME_ENUMERATE` limit is accepted as a documented Low with the existing ABI preserved and an additive, versioned enumeration interface for any future expansion; (3) accounts `OP_STATUS` is accepted as an unauthenticated readiness and owner-state probe that discloses no credentials and grants no authorization; (4) the protected `tools/README.md` correction is approved and applied (`seven` to `eight`, `storage_write` added after `storage_probe` in lines 52-54). The decisions are recorded as D-147 in [NOVA-OS-PROJECT-DECISIONS.md](documentation/development/NOVA-OS-PROJECT-DECISIONS.md) and in the [FS-1 acceptance report](documentation/reports/FS-1-ACCEPTANCE-REPORT.md).
- **Candidate unchanged:** the 2026-12-23 candidate `build/testing/nova-os-uefi-candidate.iso` (21,166,080 bytes, SHA-256 `fc8ef656967e40135e575f39aaefec82d9445e75fb89896439f64558f4f220c8`, `source_dirty: true`), its validation record and the eleven runtime acceptance results are intact. This closeout changed documentation only after the candidate was built; the candidate is not an exact snapshot of the final working tree. Closeout documentation checks (`closeout-*.log` under `D:\Nova OS logs\final-evidence-identity`) passed. CI and physical hardware remain **NOT RUN**; the candidate remains unpromoted; no commit or push was done.

### FS-1 final independent re-audit and acceptance candidate (2026-12-23, uncommitted)

- **Final independent audit:** A second, separate read-only independent audit pass inspected the uncommitted FS-1 tree, candidate and evidence. It recorded no Critical or High findings and two Medium findings, both fixed and retested: **M-A** — unauthenticated built-in apps could obtain privileged endpoints from the service-manager registry and privileged update/recovery/package/settings handlers did not check caller identity; the registry now validates the call-48 caller identity and lets unauthenticated apps resolve only display, logging, settings, package and storage, requires System for `OP_LIST`, `OP_STOP_SERVICE` and non-allowlisted `OP_GET_SERVICE`/`OP_STATUS`, update and recovery require System for `OP_PROCESS`/`OP_STOP`, package requires System for `OP_STOP` and mutations, settings requires System for `OP_RESET`, and `CallerIdentity::is_system_service()` is shared; Settings `OP_GET`/`OP_SET`/`OP_STATUS` and package/update/recovery read operations validate identity and remain available to built-in apps without an OS-wide login gate (owner decision). **M-B** — live `User` principals survived an accounts service restart even though accounts session state is process-local; `PrincipalTable::revoke_all_users()` now lowers every live `User` principal to `Unauthenticated` with PID/instance preserved, and kernel capability teardown calls it when the last `IdentityAuthority` holder exits; the QEMU `storage_write` cleanup fixture binds a standard user before exit and `core/test_boot.py` requires `[IDENTITY] revoked live user principals after authority exit: 1`. Lows: fixed legacy `VOLUMES`/`VOLUME_ENUMERATE` slot count, unauthenticated accounts `OP_STATUS` status probe, documentation drift (stack 51,872/11,975 samples, 52 calls 0-51, protected `tools/README.md` quote lines 52-54) and existing product limits are documented in the acceptance report; revocation does not retract an already queued in-flight IPC message (Informational; receivers authorize at dispatch).
- **Validation on the rebuilt uncommitted tree `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`):** Candidate ISO `build/testing/nova-os-uefi-candidate.iso` is 21,166,080 bytes with SHA-256 `fc8ef656967e40135e575f39aaefec82d9445e75fb89896439f64558f4f220c8` and passed all eight sequential QEMU/OVMF boot tests in `reaudit-boot-suite` (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`); `storage_write` passed standalone (`reaudit-storage-write`) and in the suite with the legacy summary unchanged (`volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2 faults=0 negatives=22`), 38 identity negatives, `principal_revoke=pass`, the accounts runtime fixture, `[IDENTITY] revoked live user principals after authority exit: 1`, `[STORAGE] reaped dead owner handles: 1`, measured `STATS` (stack 51,872/81,920 B, 11,975 samples, static 43,568/65,536 B, cache 0, open files/dirs 4/2), reboot persistence and the `blkdebug` flush-fault boot. Host checks passed: 2,062 workspace tests across 70 binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), formatting, host/freestanding and five kernel-feature Clippy configurations, `nova verify`, `nova links`, badge check, Markdown lint and `git diff --check`. All eleven runtime acceptance scenarios passed on this candidate under `D:\Nova OS logs\final-evidence-identity\reaudit-acceptance`; logs are `reaudit-host-checks.log`, `reaudit-devtools.log`, `reaudit-build.log`, `reaudit-storage-write.log`, `reaudit-boot-suite.log` and `reaudit-acceptance-*.log`. The previous testing artifact is `build/testing/nova-os-uefi-previous.iso` (SHA-256 `ab8ae041c9788a351a6b0ce67f3e16fa538e0e052538ac1f1a6c17dd9550903d`). CI is **NOT RUN** and physical-hardware validation is **NOT RUN** for this uncommitted tree; the candidate remains unpromoted. The 2026-12-22 record below is retained as history.

### FS-1 identity, accounts caller authorization and runtime storage acceptance (2026-12-22, uncommitted)

- **Kernel process principals and additive ABI:** ABI `0x0410`, `ABI_RECORD_VERSION = 1` and calls 0-47 are unchanged; calls 48-51 are additive. `CallerIdentity` is 72 bytes with independent `abi_version = 1`. Call 48 `SYS_IPC_RECEIVE_IDENTITY` keeps the 48-byte `IpcReceiveRequest` and returns a 136-byte reply (64-byte `IpcReceiveResponse` + 72-byte identity) captured atomically with the message; call 49 `SYS_IDENTITY_BIND` takes 72 bytes and returns 24 bytes, binds live User targets as Standard/Administrator, supports role-`None` revocation with zero account fields to Unauthenticated with the same PID/instance, rejects zombie/dead/stale targets and protects System; call 50 `SYS_IDENTITY_INFO` is a self-only 8-byte request / 80-byte reply; call 51 `SYS_IDENTITY_VERIFY` is a System-only 24-byte request / 16-byte reply returning one liveness bit for a known PID/instance and never identity fields. Transactional IPC and error paths deliver zeroed identities; transferring endpoints never changes the recorded sender. Built-in user-facing apps use the parent-derived application launch path rather than System.
- **Accounts caller binding:** The accounts service requires System for `OP_CREATE_OWNER`, refuses System callers or cross-process preemption on sign-in, authorizes list/password change/lock/sign-out only for the exact bound caller, allows unlock only from the same revoked process instance and rebinds with a fresh generation, revokes the kernel principal on lock/sign-out, restores the previous session when a bind fails and clears stale bindings through `SYS_IDENTITY_VERIFY`. A host-tested `nova-accounts::authority` policy module and session rollback tests cover these rules; role-`None` revocation cascades to every other live `User` principal sharing the revoked `session_generation` (inherited raw children) while independent sessions and System stay valid, and the `storage_write` diagnostic starts the real accounts service (test-only service-control capability and transferable storage endpoint under `storage-write-test`) to exercise the live handlers, reporting `[STORAGE-WRITE] accounts bootstrap=pass negatives=2` and `[STORAGE-WRITE] accounts runtime auth=pass owner=created lock=pass unlock=pass signout=pass negatives=6`.
- **Storage runtime authorization and reaping:** Every sensitive storage operation authorizes from the kernel-delivered identity with explicit system and per-user mount grants; the fixed `Credentials(0, 0)` shortcut is removed, UID 0 has no bypass, an administrator still needs a data grant, and only System or an authenticated Administrator may unmount, force-unmount, mutate grants, enumerate partitions, read statistics or issue global flush. every volume-indexed handler authenticates before mount-mode, refusal or missing-slot checks, including `write_denial_status`, `MOUNT_GRANT`, `MOUNT_INFO`, `VOLUME_RECORD` and `FLUSH_VOLUME`; the legacy `VOLUMES` reply and `VOLUME_ENUMERATE` keep fixed slot counts with hidden zeroed entries (documented Low). At request dispatch storage verifies live handle owners with `SYS_IDENTITY_VERIFY` and reclaims handles of dead process instances, releasing lifecycle counts and logging `[STORAGE] reaped dead owner handles: N`; reaping is request-driven, not asynchronous.
- **Validation on uncommitted tree `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`):** Candidate ISO `build/testing/nova-os-uefi-candidate.iso` is 21,161,984 bytes with SHA-256 `ab8ae041c9788a351a6b0ce67f3e16fa538e0e052538ac1f1a6c17dd9550903d` and passed all eight sequential QEMU/OVMF boot tests (`normal`, `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) in `final-boot-suite-2`. `storage_write` passed standalone (`final-storage-write-2`) and in the suite with the legacy summary unchanged (`volumes=2 streams=2 bytes=73024 flushes=3 unmounts=2 faults=0 negatives=22`), the identity suite line `auth=pass users=2 revoked=1 stale=rejected foreign=rejected invalid=rejected admin=ok negatives=38 principal_revoke=pass`, the accounts lines above, dead-owner handle reaping before the verifier probe and clean unmount, `STATS stack=51872 stack_limit=81920 samples=11975 static=43568 static_limit=65536 cache=0 open_files=4 open_dirs=2 reply=7200 partitions=6 volumes=2`, `REBOOT volumes=2 files=2 bytes=73024` with identical volume IDs and an unchanged disk hash, and the dirty-mount `blkdebug` fault boot (`retained=2 mounted=2 dirty=2`, `volumes=2 failed_mutations=2 failed_flushes=4 refused_unmounts=3 negatives=10`). `storage_probe` reported `volumes=5 dirs=4 reads=10 negative=30`, `partitions=8 mounted=5 unrecognized=2 slot_limit=1`. Host checks passed: 2,061 workspace tests across 70 binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32 badges, formatting, host/freestanding and five kernel-feature Clippy configurations, `nova verify` (124 Markdown files), `nova links`, Markdown lint (125 files, including the untracked FS-1 acceptance report) and `git diff --check`, with logs `identity-host-checks-5.log` and `identity-build-final-3.log` (both exit 0) under `D:\Nova OS logs\final-evidence-identity`. One fresh independent audit pass found no unresolved Critical, High or Medium findings (M1 cascade revocation and M2 accounts runtime coverage fixed and retested; fixed slot counts in `VOLUMES`/`VOLUME_ENUMERATE` recorded as Low). Runtime acceptance evidence is under `D:\Nova OS logs\final-evidence-identity\final-acceptance`; all eleven scenarios passed on this candidate (`logging`, `ui`, `update`, `recovery`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `boot-switch`, `install`). `boot-switch` and `install` passed in clean standalone reruns after two earlier `boot-switch` attempts under concurrent installer load failed transiently on `no writable volume` (kept in `failed-under-load`) and the first `install` attempt was interrupted before completion; the complete installer run reported `ok: true` and `PASS` for installer completion, installed-disk verification and boot, signed setup spawn, disk-backed setup and application launch, first-run setup completion, account and settings persistence and second boot skipping setup. CI is **NOT RUN** for uncommitted work, physical hardware is **NOT RUN**, and the work remains unpromoted with known-good hashes unchanged. Protected `tools/README.md` remains unedited and still needs the owner-approved eight-test wording correction.

### FS-1 closure and final-acceptance preparation (2026-12-22, pre-identity record, superseded)

- **Partition enumeration:** opcode 23 `PARTITION_ENUMERATE` returns every validated GPT partition in bounded 64-entry, 112-byte-entry pages (7,200-byte reply). Each entry separates detected signature hint (exFAT, NTFS, FAT variants, ext2/3/4, XFS, NovaFS), validated filesystem type, format recognition/support, metadata validation, mount mode, refusal reason and duplicate-ID/slot-limit state. Unrecognized, disabled, mount-failed and duplicate-ID-rejected partitions remain visible and are never mounted, formatted or modified by discovery. Opcode 22 keeps its existing mounted/tombstone slots and appends non-slot partitions up to five entries. Host tests cover FAT12/FAT16/FAT32 signature offsets, malformed signature rejection, all classifier state transitions (including defensive duplicate-ID, slot-limit and read-failure paths), corrupt-NovaFS classification and opcode-22 append selection. The `storage_probe` QEMU fixture checks read-only mounts, unrecognized partitions and slot-limit refusal (eight partitions, five mounted); `storage_write` checks live read-write mounts, unmounted tombstones, unrecognized, disabled exFAT, corrupt FAT32 mount-failure and corrupt-NovaFS damaged states, plus opcode-22 appending of three non-slot entries.
- **Directory continuation and streaming:** opcode 24 `LIST_DIR_V2` returns four entries per page with a single-use 64-bit continuation token stored in the live directory-handle slot and rotated on each successful page. Token zero restarts; replayed, forged, foreign-handle, closed-handle and stale legacy-cookie cases fail deterministically (`STATUS_STALE_CONTINUATION = 25`, `STATUS_STALE_HANDLE`), and legacy opcode 4 (`LIST_DIR`) carries the low 32 token bits in `DirEntry.cookie`. `max_entries == 0` is rejected with `STATUS_INVALID_ARGUMENT` for both legacy `LIST_DIR` and `LIST_DIR_V2`. FAT32 read enumeration uses a paged `DirectoryPage` visitor and NovaFS pages over its sorted 16-entry directory, both streaming into the bounded reply; the 64-entry/5,120 B static directory cache is removed (cache budget 0 B / limit 0 B). The `storage_write` probe enumerates a 71-entry FAT32 root and a 16-entry NovaFS directory across pages while creating an entry mid-enumeration.
- **Resource measurement:** opcode 25 `STORAGE_STATS` reports stack high-water, samples, static table budget, zero cache, open-file/open-directory peaks and largest reply. The 2026-12-22 `storage_write` boot measured 51,600 B of stack use out of 65,536 B (10,421 samples), leaving only 13.9 KiB margin, so the service stack was raised from 16 to 20 pages (81,920 B; kernel `STORAGE_SERVICE_STACK_PAGES = 20`). Final debug `storage_service.elf`: `.text` 178,292 B, `.rodata` 18,496 B, `.data` 5,712 B, `.bss` 36,864 B, loaded total 239,364 B, 60 image pages including alignment (245,760 B), 20-page stack, upper bound 80 pages (327,680 B); static accounted tables 42,128 B of 65,536 B, cache 0 B, open-file peak 2, open-directory peak 2, largest reply 7,200 B, no heap.
- **Crash consistency:** host fault sweeps in `nova-filesystem` fail every individual write call and every flush call for FAT32 create, long-name create, mkdir, extend, rewrite, truncate, delete, rename and flush, and for NovaFS create, mkdir, extend, rewrite, 10 KB write, truncate, delete, rename and `fsync`. FAT32 remounts and preserves the unrelated canary/directory but is **not journaled**: interruption inside an in-place metadata update can leave stale size/chain linkage, orphaned clusters or both names after rename, and there is no fsck/repair or torn-sector/power-loss claim. NovaFS recovery remounts read-write, passes `verify`/`fsck`, and compares the complete recovered directory tree and file contents against exactly the previous snapshot or the complete successful new snapshot (including canary/base-file content, created/deleted/renamed entries and any truncated/rewritten bytes); any mixed state or unexpected generation fails the sweep.
- **Protocol/ABI:** opcodes 1-25 are unique and stable; new records are additive at `ABI_RECORD_VERSION = 1` with compile-time size/offset assertions and exact-length/reserved-field validation. Unknown opcodes (26+) return `STATUS_NOT_SUPPORTED`. No established ABI was changed. The protected `tools/README.md` still said seven QEMU tests instead of eight at that time; the narrow correction (`seven` → `eight`, add `storage_write` after `storage_probe`) was approved and applied on 2026-12-26 (D-147).
- **Docs:** active storage, filesystem, testing, process, memory, evidence and status documents now describe opcodes 22-25, partition states, continuation semantics, crash guarantees, measured budgets, the refined identity design and the filesystem-neutral installer partition protocol. Authenticated caller identity remains design-only: the recommended kernel-managed process principal plus additive identity-bearing receive syscall/ABI awaits owner approval, and no runtime per-user enforcement is claimed.
- **Validation on uncommitted tree `d51b31d9048b677953151c7c81380d4352c66884`:** final candidate ISO `177465fd748c7c5bd3c342ba296d7a2674281a59f33265d4713abc1c1434544e` (20,987,904 bytes, `source_dirty: true`) passed all eight QEMU/OVMF boot tests (`storage_probe`: `volumes=5 dirs=4 reads=10 negative=30` and `partitions=8 mounted=5 unrecognized=2 slot_limit=1`; `storage_write`: all three boots, `negatives=22`, six partition states, stack 51,600/81,920 B with 10,581 samples, static 42,128/65,536 B, cache 0 B, open-file/dir peaks 2/2, largest reply 7,200 B). Host checks passed: 2,031 workspace tests across 70 test binaries, 11 devtools tests, 173 Python tooling tests (1 skipped), 32-badge check, formatting, host/freestanding and five kernel-feature Clippy configurations, `nova verify` (124 Markdown files), `nova links`, Markdown lint (124 files), `git diff --check`. Runtime acceptance passed all eleven scenarios on this candidate (`logging`, `ui`, `update`, `recovery`, `boot-switch`, `disk-nexe`, `usb`, `window`, `audio`, `network`, `install`); `install` reported `ok: true` and `PASS` for installer completion, installed-disk verification and boot, signed setup spawn, disk-backed setup and application launch, first-run setup completion, account and settings persistence, and second boot skipping setup, with logs under `D:\Nova OS logs\acceptance-auditfix`. CI for uncommitted work, physical-hardware validation and runtime per-user authorization remain **NOT RUN/NOT IMPLEMENTED**; known-good ISOs are untouched (`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`, `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676`) and the candidate remains unpromoted.

### FS-1 storage foundation completion (2026-12-21, uncommitted)

- The storage suite now has eight sequential QEMU/OVMF tests with the new writable `storage_write` diagnostic (writable FAT32 + NovaFS fixture, `blkdebug` flush-fault injection) and the extended read-only `storage_probe` (`volumes=3 dirs=4 reads=10 negative=30`). The writable test passes three boots: streaming writes, flushes, busy unmount refusal, forced unmount, stale handles, tombstone enumeration and distinct volume IDs; reboot persistence of both 36,512-byte files with identical IDs and an unchanged disk; and a fault boot where failed mutations and flushes leave both mounts dirty and mounted, three unmounts are refused (including forced unmounts of the dirty FAT32 and NovaFS volumes), and global flush attempts volume 0 and continues to volume 1 with I/O errors.
- Volume identity derivation uses GPT GUID, geometry, filesystem type and serial only; labels and discovery order are excluded. Duplicate later IDs are rejected fail-closed and logged. `VOLUME_ENUMERATE` (opcode 22) is additive with reviewed request, entry and reply layouts; all opcodes 17-22 and records were audited for bounds, errors and handle-generation safety.
- Remaining FS-1 work: bounded paths and names, streaming large-file I/O, compile-time cache budgets, dirty tracking with forced-unmount refusal that never discards dirty data, and an explicit service stack of 16 pages (64 KiB). Design-only sections cover authenticated caller identity (no runtime per-user enforcement claim; additive ABI needs owner approval) and the installer partition protocol. No established ABI was changed.
- Evidence on uncommitted tree `d51b31d9048b677953151c7c81380d4352c66884` (`source_dirty: true`): candidate ISO `9aa28038bd081b8be47d9f939e6143d9093824ffe06a033ef8f508882d259e5f` (21,626,880 bytes) passed all eight boot tests. Host checks passed: 2,024 workspace tests, 173 Python tooling tests (1 skipped), formatting, host/freestanding and five kernel-feature Clippy configurations, `nova verify`, `nova links`, Markdown lint (124 files), `git diff --check`. Devtools tests, runtime acceptance scenarios, CI and physical-hardware validation were not re-run or remain **NOT RUN** for this change set. Measured debug `storage_service.elf` memory: 233,340 B loaded sections (59 image pages including alignment) plus a 16-page (65,536 B) stack, upper bound 75 pages (307,200 B); static table budget 42,512 B of 65,536 B and directory cache 5,120 B of 8,192 B; no heap.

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
