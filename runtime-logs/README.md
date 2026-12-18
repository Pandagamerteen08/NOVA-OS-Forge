# NOVA OS Application Runtime Logs

This directory is the in-repository home for application and service runtime
logs. It is separate from development, build, agent and troubleshooting logs.
Development execution records stay outside the repository under the existing
`D:\Nova OS logs` directory. Application runtime output must not be written
under paths such as `D:\Nova OS logs\main\nova-run`.

**Status:** The directory layout, retention policy and separation rules are
owner-approved. NOVA OS does not yet have a live ring-3 file log sink, so no
runtime logger is claimed by this document. The canonical policy is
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

- Live logs are written to the writable NOVA system volume on a running system.
- This repository tree is the canonical naming and policy tree. The QEMU test
  harness mirrors live logs into the matching directory after a run.
- Errors, warnings and boot/session summaries persist across reboots.
- Verbose Info and Debug records stay in memory unless the configured level
  permits them to persist.
- Diagnostic verbosity is controlled in Settings with `Error`, `Warning`,
  `Info` and `Debug`. The default is `Info`.
- No runtime log directory, sample log or log policy file is placed in the ISO.
  NOVA creates the directories on the writable system volume at runtime.

## Rotation and limits

- Each active log file is capped at 128 KiB.
- A component rotates its active file at startup.
- Each component keeps at most three previous files.
- Rotation must never block boot or application startup. A full or unavailable
  log volume must drop or mark records instead of stalling the application.

## Verification status

- **Host-tested:** directory layout, ignore rules and policy links are checked
  by repository verification.
- **Implemented:** no live ring-3 application file logger, no live Settings log
  level control, and no automatic host mirroring of live NOVA logs yet.
- **Not run:** QEMU verification of per-component live logs, persistence,
  rotation and mirroring. Add that evidence before marking those features
  complete.
