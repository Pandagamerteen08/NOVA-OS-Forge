# Changelog

All notable changes to NOVA OS are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). NOVA OS does not
publish versioned releases yet, so entries are grouped by date.

## Unreleased

## 2026-12-11

### Added

- A `.gitkeep` file in every directory that `.gitignore` does not exclude, so
  the whole planned tree is visible on GitHub. Empty folders keep their
  placeholder; populated folders gained one too.
- Mermaid diagrams: the verified boot path in `documentation/boot/BOOT-PLAN.md`
  and the development workflow in
  `documentation/development/DEVELOPMENT-WORKFLOW.md`.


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
- `documentation/README.md`, an index of every document.
- 327 `.gitkeep` placeholders, so the planned folders appear on GitHub.
- `images/`, with `screenshots/` and `diagrams/`, for files that a reader can
  open. It holds media of NOVA itself. Shipped icons, fonts, sounds, themes
  and wallpapers stay in `assets/`.
- Section 6 of `RELEASE-PROCESS.md`: the checklist to run before the
  repository becomes public.

### Changed

- `README.md` navigation: one Documentation section points to the index, the
  contributing guide and the security policy. Repeated links were removed from
  the document and governance lists, and the closing Security section moved
  into Hardware compatibility.
- `.gitattributes` stops counting `tools/limine/limine.c`, vendored Limine
  source that was about a quarter of the tree by bytes. The `*.c` and `*.h`
  rules stay active, so NOVA C code still counts as C.


- The repository became public on 2026-12-11. Private vulnerability reporting,
  secret scanning and push protection are enabled.
- Nine placeholder folders that repeated a sibling under a second name were
  removed. The kept names are `filesystems`, `partitioning`, `window-manager`,
  `nova-explorer`, `nova-taskbar`, `nova-task-monitor`, `code-generation`,
  `debugger` and `packaging`.
- The media folders moved from `documentation/images/` to `images/` at the
  repository root. `documentation/README.md` lost its Media section.
- `README.md` gained a Documentation section. It links the documentation
  index, `CONTRIBUTING.md`, `SECURITY.md` and `images/`.
- `.gitattributes` marks PNG, JPEG, GIF, WebP, MP4 and WebM as binary, and
  SVG as text with LF line endings.
- `audio/drivers/` was removed. Audio driver work belongs in `drivers/audio/`.
  The rest of `audio/` holds code, not media files.
- `.vscode/tasks.json` chooses the POSIX or the PowerShell entry point by host.
- `README.md` describes the host table, the command table and the governance
  documents, and opens with the repository description.
- `.gitattributes` counts `scripts/nova` as Shell and keeps Limine's C source
  counted, so C appears in the language list. Limine's generated binary header
  and the data and prose formats stay out of the count.
- `MASTER-ARCHITECTURE-AND-ROADMAP.md`, `BOOT-PLAN.md`, `TESTING-STRATEGY.md`
  and `CROSS-PLATFORM-TOOLING.md` now describe the allocator, the descriptor
  tables, PCI discovery and the green CI run as they are.
- `third-party/INVENTORY.md` records the owner decision to keep the OVMF
  payloads under BSD-2-Clause-Patent.

### Fixed

- `crates/memory/src/frame.rs` used `(a + b - 1) / b` where Clippy requires
  `div_ceil`. That lint failed the CI run on `main`.
- `scripts/core/verify.py` rejected `.github/ISSUE_TEMPLATE`, which GitHub
  requires in capitals, and failed the verify step on every host.
- `LICENSE` lost the leading markdownlint comment, so GitHub now detects
  GPL-3.0 instead of "Other". The GPL text itself is unchanged.

### Kept as they were

- The ten PowerShell scripts in `scripts/` are unchanged.
