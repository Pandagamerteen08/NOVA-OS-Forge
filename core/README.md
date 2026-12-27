# Shared Python tooling

This folder holds the Python implementation used by both platform folders:

- `scripts/unix/` for Linux, Unix and macOS
- `scripts/windows/` for Windows

There is one copy. Do not copy it into either platform folder.

The entry point is `cli.py`. Both platform entry points forward to it. All
Windows task scripts are thin wrappers over `scripts/windows/nova.ps1` and the
shared CLI. Commands include `build`, `boot-test`, `promote-known-good`,
`check`, `test`, `format`, `verify`, `links`, `badges`, `env`, `clean`
and `vm`.

Key modules:

- `project.py` holds shared paths, host detection, subprocess helpers,
  validation-record path selection and optional report buffering.
- `build.py` builds and validates the single-entry production ISO (`NOVA OS`,
  normal kernel, allowlisted runtime assets), builds temporary isolated
  diagnostic images and handles explicit known-good promotion.
- `test_boot.py` runs the eight-test QEMU suite (`normal`, `storage_probe`,
  `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`), reads
  `boot_markers.json` and writes the validation record only after all eight
  tests pass.
- `verify.py` runs repository structure, placeholder, reference, link, badge
  and media checks.
- `media.py` validates visual-only media assets, indexes, alt text and
  references.
- `links.py` checks internal Markdown links and heading anchors; `verify.py`
  also runs it.
- `badges.py` renders, validates and refreshes the custom NOVA badges.
- `capture_evidence.py` boots the single-entry production ISO in QEMU without
  menu input and saves a genuine framebuffer PNG with the QEMU monitor
  `screendump` command. It is a helper script, not a `cli.py` command.
- `clean.py` removes disposable staging, `core/__pycache__` and legacy
  generated logs/reports while preserving authoritative artifacts;
  `--include-target` also removes `target/` and `devtools/target/`.

Routine diagnostics use terminal output or system-temp files. Local ISO
artifacts are organized as the sibling directories `build/production/`,
`build/testing/` and `build/known good ISO/`. The one machine-readable
validation record is
`build/testing/nova-os-uefi-candidate.validation.json`; current and previous
testing manifests, checksums and validation records are rotated together.

Tests live in `core/test_*.py`, including `test_badges.py`, `test_build.py`,
`test_language_classification.py`, `test_links.py`, `test_media.py` and
`test_reporting.py`. Run them with
`python -m unittest discover -s core -p 'test_*.py'`.

[Back to top](#shared-python-tooling)
