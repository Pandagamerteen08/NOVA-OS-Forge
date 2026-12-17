# Shared Python tooling

This folder holds the Python implementation used by both platform folders:

- `scripts/unix/` for Linux, Unix and macOS
- `scripts/windows/` for Windows

There is one copy. Do not copy it into either platform folder.

The entry point is `cli.py`. Both platform entry points forward to it. All
Windows task scripts are thin wrappers over `scripts/windows/nova.ps1` and the
shared CLI. Commands include `build`, `boot-test`, `promote-known-good`,
`check`, `test`, `format`, `verify`, `links`, `badges`, `env`, `clean`,
`report` and `vm`.

Key modules:

- `project.py` holds shared paths, host detection, subprocess helpers,
  validation-record path selection and optional report buffering.
- `build.py` builds and validates the consolidated candidate ISO and handles
  explicit known-good promotion.
- `test_boot.py` runs the QEMU boot suite, reads `boot_markers.json` and writes
  the validation record only after all six entries pass.
- `verify.py` runs repository structure, reference, link, badge and media
  checks.
- `media.py` validates visual-only media assets, indexes, alt text and
  references.
- `links.py` checks internal Markdown links and heading anchors; `verify.py`
  also runs it.
- `badges.py` renders, validates and refreshes the custom NOVA badges.
- `capture_evidence.py` boots the ISO in QEMU and saves a genuine framebuffer
  PNG with the QEMU monitor `screendump` command. It is a helper script, not a
  `cli.py` command.
- `clean.py` removes disposable staging and legacy generated logs/reports
  while preserving authoritative artifacts.
- `report_toolchains.py` reports host toolchains and required-tool status.

Routine diagnostics use terminal output or system-temp files. The one
machine-readable validation record is
`build/candidate/nova-os-uefi-candidate.validation.json`.

Tests live in `core/test_*.py`, including `test_badges.py`, `test_build.py`,
`test_language_classification.py`, `test_links.py`, `test_media.py`,
`test_reporting.py`, `test_report_toolchains.py` and `test_repository.py`.
Run them with `python -m unittest discover -s core -p 'test_*.py'`.

[Back to top](#shared-python-tooling)
