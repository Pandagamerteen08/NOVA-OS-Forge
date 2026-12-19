# NOVA OS Application Runtime Logs

This directory is the in-repository home for application and service runtime
logs. It is separate from development, build, agent and troubleshooting logs.
Development execution records stay outside the repository under the existing
`D:\Nova OS logs` directory. Application runtime output must not be written
under paths such as `D:\Nova OS logs\main\nova-run`.

**Status:** Implemented and exercised in QEMU/OVMF runtime acceptance: a
trusted ring-3 logging service (`services/runtime-log`) accepts bounded
structured records over IPC, persists them to the writable NOVA system volume
at `/system/runtime-logs/<component>/runtime.log`, rotates files and mirrors
them into this tree through `core/runtime_logs.py`. The canonical policy is
[APPLICATION-RUNTIME-LOGS.md](../documentation/development/APPLICATION-RUNTIME-LOGS.md).

## Directory layout

Generated log files and component directories are ignored by Git. The tree is
created when a live NOVA system writes logs, or when the test harness mirrors
them from the running system.

```text
runtime-logs/
  README.md                 tracked policy entry point
  .gitignore                ignores generated logs
  startup/                  boot and startup records (for example NOVA BOOT OK, OVLE 40)
  system/                   shared system, supervisor, kernel and installation records
  session/                  shared neutral-session records
  terminal/                 Terminal application records
  files/                    Files application records
  settings-app/             Settings application records
  system-monitor/           System Monitor application records
  package-manager/          Package Manager application records
  help/                     Help application records
  setup/                    First-run setup records
  installer/                Installer records
  supervisor/               Supervisor service records
  service-manager/          Service manager records
  storage/                  Storage service records
  device-manager/           Device manager records
  settings/                 Settings service records
  accounts/                 Accounts service records
  package/                  Package service records
  audio/                    Audio service records
  network/                  Network service records
  display/                  Display service records
```

Boot and startup records such as `NOVA BOOT OK` and `OVLE 40` belong under
`runtime-logs/startup/`, not in a mixed development-log directory. Component
IDs use the approved source names. `settings-app` is the Settings application;
`settings` is the Settings service. `system` and `session` are shared areas and
are not application-owned directories.

## Storage and persistence

- Live logs are written by the trusted logging service to the writable NOVA
  system volume at `/system/runtime-logs/<component>/runtime.log`.
- Records are JSON lines with `seq`, `level`, `component` and `message` fields.
  The component field must be one of the approved component IDs above.
- This repository tree is the canonical naming and policy tree. The QEMU test
  harness mirrors live logs into the matching directory after a run.
- Errors, warnings and Info records persist when permitted by the configured
  level; Debug records are suppressed by default. Filtered records are counted
  in memory by the logging service.
- Diagnostic verbosity is controlled in Settings with `Error`, `Warning`,
  `Info` and `Debug`. The default is `Info`. The trusted Settings service
  persists the key `diagnostics.runtime_log_level` and mirrors it to
  `/system/runtime-log-level`, which the logging service re-reads for each
  record.
- No runtime log directory, sample log or log policy file is placed in the ISO.
  NOVA creates the directories on the writable system volume at runtime.

## Rotation and limits

- Each active log file is capped at 128 KiB. A record that would exceed the
  cap rotates the active file first.
- When a component first logs in a service run, its existing `runtime.log` is
  rotated to `runtime.log.1`; older files shift to `.2` and `.3`.
- Each component keeps at most three previous files (`runtime.log.1` to `.3`).
- Rotation must never block boot or application startup. A full or unavailable
  log volume returns an error and keeps the service alive instead of stalling
  the application.

## Implementation and verification status

- **Implemented and runtime-tested:** `services/runtime-log` (storage-backed
  sink, allowlisted component directories, rotation, level filtering,
  malformed request rejection and storage-failure handling), client helpers in
  `applications/pre-desktop-common.rs` and `services/setup`, runtime log calls
  in the pre-desktop applications and setup, supervisor/startup boot summary
  wiring, and the Settings verbosity key and UI row.
- **Host-tested:** FAT-volume log reader and mirror (`core/runtime_logs.py`,
  `core/test_runtime_logs.py`), directory layout, ignore rules, policy links
  and the settings schema/runtime-log-level default.
- **QEMU/OVMF-tested:** `logging` and `ui` scenarios cover per-component files,
  default Info suppression of Debug, Settings change to Debug persisting across
  reboot, per-service-run rotation with `.1`–`.3` retention, and host mirroring.
  Storage-unavailable/I/O-failure handling and the 128 KiB size-triggered
  rotation path are source-reviewed only. Physical hardware is **NOT RUN**.
