# Application Runtime Log Policy

**Status:** Owner-approved policy and repository layout, implemented in the
ring-3 logging service and Settings/client and verified by the `logging` and
`ui` runtime acceptance scenarios on the QEMU/OVMF candidate ISO, with
clean-ISO runtime-log extraction and in-repository host mirroring. This page
does not claim physical-hardware validation.

**Approval date:** 2026-12-18.

## 1. Purpose and separation

Application runtime logs record what a running NOVA OS application or service
did: boot and startup markers, session handoff, errors, warnings and runtime
summaries. They are different from development-operation records.

| Record kind | Location | Examples |
| --- | --- | --- |
| Application runtime logs | Inside `D:\NOVA-OS-Forge`, under `runtime-logs/` | `NOVA BOOT OK`, `OVLE 40`, application errors, session summaries |
| Freebuff/development execution logs | Existing `D:\Nova OS logs` directory | Build diagnostics, agent logs, test transcripts, troubleshooting evidence |
| Build artifacts | Existing ignored `build/` staging and `target/` directories | Kernels, diagnostic images, candidate ISOs |
| ISO artifacts | `build/testing/`, `build/known good ISO/`, `build/production/` | Candidate, known-good and future production ISOs |

Application runtime output must not be placed under an external development
path such as `D:\Nova OS logs\main\nova-run`. Existing history under
`D:\Nova OS logs` is preserved as historical development evidence; it is not
migrated or deleted by this policy.

## 2. Repository layout

```text
runtime-logs/
  README.md
  .gitignore
  startup/            boot/startup records (NOVA BOOT OK, OVLE 40)
  system/             shared system, supervisor, kernel and installation records
  session/            shared neutral-session records
  terminal/
  files/
  settings-app/
  system-monitor/
  package-manager/
  help/
  setup/
  installer/
  supervisor/
  service-manager/
  storage/
  device-manager/
  settings/
  accounts/
  package/
  audio/
  network/
  display/
```

- Every application and service has its own directory named by stable
  component ID.
- `runtime-logs/startup/` holds boot and startup records such as `NOVA BOOT OK`
  and `OVLE 40`.
- Shared session records use `runtime-logs/session/`.
- Shared system, supervisor, kernel and installation records use
  `runtime-logs/system/`.
- `settings-app` is the Settings application. `settings` is the Settings
  service.
- Generated logs and component directories are ignored by Git. The root
  README and `.gitignore` remain tracked. No `.gitkeep` placeholders are used.

## 3. Live storage and mirroring

NOVA OS runs in its own address space and filesystem. It cannot write directly
to the host repository while booted.

1. On a running NOVA system, components write logs to the writable NOVA system
   volume using the component directories above.
2. The in-repository `runtime-logs/` tree is the canonical naming and policy
   tree.
3. The QEMU test harness mirrors live NOVA logs from the test system into the
   matching in-repository directory after a run.
4. Mirrored files remain local and ignored by Git. Recorded evidence is kept
   in explicit test reports outside the source tree, not committed as runtime
   logs.

ISO images carry no runtime log directories or sample logs. The logging
directories are created on the writable system volume only when NOVA runs.

## 4. File naming, persistence and rotation

- Each component writes its active runtime stream to
  `/system/runtime-logs/<component>/runtime.log` on the writable NOVA system
  volume. Shared areas use the same convention (`system/`, `session/`).
- Records are JSON lines with `seq`, `level`, `component` and `message` fields.
  The trusted logging service validates the component against the approved
  allowlist and rejects malformed records without panicking.
- Errors, warnings and boot/session summaries persist when permitted by the
  configured level. Info and Debug records above the configured threshold are
  counted as filtered in memory and are not written to storage.
- Each active file is capped at 128 KiB. The service rotates before an append
  that would exceed the cap.
- When a component first logs in a logging-service run, its existing
  `runtime.log` is rotated to `runtime.log.1`; previous files shift to `.2` and
  `.3`, and the oldest is removed. Each component keeps at most three previous
  files.
- Rotation and write failures are bounded and never panic. If storage is
  unavailable or a write fails, the service returns a status, keeps running,
  and reports the failure on the serial diagnostic stream.
- The logging endpoint is a synchronous copy-through IPC endpoint with one
  pending-sender slot. A second concurrent caller receives `STATUS_BUSY` and
  its message is not delivered. Every runtime-log client (pre-desktop
  applications, Terminal, first-run setup, supervisor and the service helper)
  retries `STATUS_BUSY` after a yield with a bounded limit
  (`nova_syscall::ipc_call_retry_busy`, 200 retries); other statuses are never
  retried, so a delivered message is not duplicated. The service-registry
  lookup path uses the same policy; setup and Terminal resolve the logging
  endpoint with 64 attempts. Other synchronous IPC calls outside the
  runtime-log and registry paths still treat `STATUS_BUSY` as a plain error.
- The logging service's own records use the shared `system` component with a
  `logging-service` message prefix.

## 5. Diagnostic verbosity

Settings controls application runtime log verbosity with these levels:

- `Error`
- `Warning`
- `Info` (default)
- `Debug`

The trusted Settings service persists `diagnostics.runtime_log_level` in the
settings snapshot and writes the canonical level word to
`/system/runtime-log-level`. The logging service refreshes that file for every
request, so a change takes effect on the next record without reinstalling an
application. The default is `Info`; Debug records are suppressed until Debug
is selected. Filtering uses numeric thresholds: at `Error` only errors persist,
`Warning` adds warnings, `Info` adds info, and `Debug` adds debug records.

## 6. Implementation boundary

**Implemented and runtime-tested in QEMU/OVMF:**

- `services/runtime-log` trusted ring-3 service with fixed request/reply IPC
  (magic `NVRL`, version 1), storage-backed append/rotation, allowlisted
  components and level file refresh. Write and rotation failures are handled
  defensively so the service keeps running; that failure path is
  source-reviewed, not fault-injected.
- Client helper in `applications/pre-desktop-common.rs` and a lower-level
  `send_runtime_log` helper in `services/service-manager/src/common.rs`.
- Runtime log calls in Terminal, Files, Settings app, System Monitor, Package
  Manager, Help and first-run Setup, plus the Settings verbosity row.
- Persisted schema key `diagnostics.runtime_log_level` (default `Info`) and
  aliases `runtime_log_level`, `runtime_log_verbosity` and `logging.level` in
  the Settings service.
- Supervisor/startup boot-summary wiring: after startup exits, the supervisor
  resolves the logging endpoint from the service registry and writes
  supervisor, startup (`NOVA BOOT OK`, boot-stage) and session records;
  `[BOOT] NOVA kernel is alive.` and `[SVC] Supervisor sent startup READY.`
  are recorded in the `startup` component.
- `core/runtime_acceptance.py` checks live creation of per-component files on a
  disposable FAT32 volume, default suppression of Debug records, Settings
  change to Debug (persisted across reboot), `runtime.log.1` holding the
  previous boot, rotation retaining only `.1`–`.3` over four boots, and
  `core/runtime_logs.py` mirroring `/system/runtime-logs/` into the
  in-repository `runtime-logs/` tree. The scenario waits for each boot's
  flushed session record on the live disk image before stopping QEMU; it does
  not use a fixed shutdown sleep. Host tests for the FAT reader and mirror
  live in `core/test_runtime_logs.py`; harness tests for the wait, QEMU exit
  detection and install failure report live in `core/test_runtime_acceptance.py`.
- ISO staging validation rejects any runtime log file in the ISO; runtime logs
  are written only to the disposable system volume and the repository mirror.
- Bounded `STATUS_BUSY` retry in all runtime-log and registry clients
  (`applications/pre-desktop-common.rs`, `applications/terminal/src/main.rs`,
  `services/setup/src/main.rs`, `services/supervisor/src/main.rs`,
  `services/service-manager/src/common.rs`) through
  `nova_syscall::ipc_call_retry_busy`, with 64-attempt logging-endpoint
  resolution in setup and Terminal. Host tests in `nova-syscall`
  cover the retry loop, the limit and the no-retry rule for other statuses.
  The `storage_write` boot fixture reproduces the contended endpoint
  deterministically: while the helper's call occupies the pending-sender slot,
  a concurrent probe call reports `STATUS_BUSY` without delivery; after the
  receiver drains the slot, the retried call no longer reports `STATUS_BUSY`.

**Remaining limits:**

- Storage-unavailable and I/O-failure behavior of the logging service is
  implemented defensively in `services/runtime-log` (memory-only mode and
  swallowed write errors) and reviewed in source only; no host unit test or
  live QEMU fault scenario exercises it. Malformed-request rejection is also
  source-reviewed, not unit-tested.
- The 128 KiB active-file cap and size-triggered rotation path are implemented
  in `services/runtime-log` but are not exercised by the QEMU logging scenario
  or host tests. The verified QEMU rotation is the per-service-run rotation
  that moves the previous `runtime.log` to `.1` and retains `.1`–`.3` across
  four boots. `core/test_runtime_logs.py` tests FAT reading, extraction and
  mirroring only.
- A log call that fails for a reason other than `STATUS_BUSY` (for example a
  five-second `STATUS_TIMEOUT` while the service is writing to storage) is
  still dropped without blocking the caller. `STATUS_TIMEOUT` is not retried
  because the delivered call may already be processed, so a retry could
  duplicate a record.
- The `logging` scenario now waits for the flushed session record on the live
  FAT disk image (the session file count increases after rotation and the
  active `session/runtime.log` contains `Neutral session started`) with a
  bounded 60 s wait and retry of transient live-image reads. QEMU exit is
  detected in `QemuRun.wait` and `wait_count`, so a dead QEMU fails fast with
  its exit code and serial tail instead of waiting for the marker timeout.

Do not treat physical-hardware log persistence as tested; it is **NOT RUN**.
The authoritative candidate manifest and validation record are under
`build/testing/`.

## 7. Related documents

- [Kernel logging core](../logging/KERNEL-LOGGING.md) — bounded kernel logging
  core and current serial-only limits.
- [ISO contents](ISO-CONTENTS.md) — actual production-format ISO file list.
- [Media and evidence labels](EVIDENCE-LABELS.md) — honest evidence wording.

[Back to top](#application-runtime-log-policy)
