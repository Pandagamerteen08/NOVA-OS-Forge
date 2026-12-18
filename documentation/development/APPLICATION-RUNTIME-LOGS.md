# Application Runtime Log Policy

**Status:** Owner-approved policy and repository layout. Live NOVA application
file logging is not implemented yet. This page defines the required structure;
it does not claim that the running OS writes these files today.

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

- Each component writes its active runtime stream to `runtime.log` inside its
  own directory. Shared areas use the same convention.
- Errors, warnings and boot/session summaries persist across reboots.
- Verbose Info and Debug records stay in memory unless the configured level
  allows persistence.
- Each active file is capped at 128 KiB.
- At startup, a component rotates its active file to the next previous-run slot.
- Each component keeps at most three previous files.
- Rotation and write failures must be bounded and must never stall boot or an
  application. A failed write drops or marks the record; it does not panic.

## 5. Diagnostic verbosity

Settings controls application runtime log verbosity with these levels:

- `Error`
- `Warning`
- `Info` (default)
- `Debug`

The setting is persisted through the trusted Settings service. The default
must not enable Debug persistence. Changing verbosity must not require
reinstalling an application.

## 6. Implementation boundary

**Implemented:** the approved repository directory policy, tracked policy
files and ignore rules.

**Not implemented:** a live ring-3 file logger, a per-component log writer,
Settings-controlled runtime log level storage, startup/summary persistence in
NOVA storage, and automatic host mirroring from the live system.

**Not run:** QEMU checks for live log creation, persistence, rotation,
128 KiB capping, three-file retention and host mirroring.

Do not describe application runtime logging as implemented until those checks
pass against a clean test ISO.

## 7. Related documents

- [Kernel logging core](../logging/KERNEL-LOGGING.md) — bounded kernel logging
  core and current serial-only limits.
- [ISO contents](ISO-CONTENTS.md) — actual production-format ISO file list.
- [Media and evidence labels](EVIDENCE-LABELS.md) — honest evidence wording.

[Back to top](#application-runtime-log-policy)
