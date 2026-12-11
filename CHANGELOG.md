# Changelog

All notable changes to NOVA OS are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). NOVA OS does not
publish versioned releases yet, so entries are grouped by date.

## Unreleased

## 2026-12-11

### Added

- Repository operations documents: `MAINTAINERS.md`,
  `RELEASE-PROCESS.md`, `ACKNOWLEDGMENTS.md`, `TRADEMARKS.md`,
  `DEPLOYMENT.md`, `COPYRIGHT.md`, `HARDWARE-SECURITY.md`,
  `API-REFERENCE.md`, `USER-GUIDE.md`, `REPRODUCIBILITY.md`,
  `NOTICE`, and `CITATION.cff`.

- Shared development tooling in `scripts/core` (Python 3 standard library only)
  with the `scripts/nova` (POSIX) and `scripts/nova.ps1` (Windows) entry points.
  Commands: `build`, `boot-test`, `check`, `clean`, `env`, `format`, `report`,
  `test`, `verify`, `vm`.
- CI on `windows-latest`, `ubuntu-latest` and `macos-latest`, plus separate
  Linux and Windows QEMU boot jobs and an advisory FreeBSD job.
- Root governance documents: `CODE_OF_CONDUCT.md`, `CONTRIBUTING.md`,
  `SECURITY.md`, `SUPPORT.md`, `TERMS_OF_SERVICE.md` (draft),
  `PRIVACY_POLICY.md` (draft).
- Issue templates: bug, feature request, architecture proposal, hardware report,
  tooling problem, documentation, performance, idea or question, with a chooser
  page that links SECURITY, SUPPORT and CONTRIBUTING.
- Labels `architecture`, `hardware` and `tooling`.
- `licenses/EDK-II-BSD-2-Clause-Patent.txt` for the OVMF payloads.
- `documentation/development/CROSS-PLATFORM-TOOLING.md`,
  `documentation/development/ARM64-PORTABILITY-NOTES.md`,
  `documentation/audit/INFRASTRUCTURE-AUDIT-2026-12-11.md` and
  `documentation/audit/VALIDATION-RESULTS-2026-12-11.md`.

### Changed

- `.vscode/tasks.json` chooses the POSIX or the PowerShell entry point by host.
- `README.md` describes the host table, the command table and the governance
  documents.

### Kept as they were

- The ten PowerShell scripts in `scripts/` are unchanged.
- `LICENSE` is unchanged (GPLv3).
