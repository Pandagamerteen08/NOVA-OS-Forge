# Shared Python tooling

This folder holds the Python implementation used by both platform folders:

- `scripts/unix/` for Linux, Unix, and macOS
- `scripts/windows/` for Windows

There is one copy. Do not copy it into either platform folder.

The entry point is `cli.py`. The platform scripts call it and pass the task name.
Commands include `build`, `boot-test`, `check`, `test`, `format`, `verify`,
`links`, `languages`, `line-counts`, `env`, `clean` and `report`.

Key modules:

- `build.py` builds and validates the consolidated test ISO candidate.
- `test_boot.py` runs the QEMU boot suite and checks `boot_markers.json`.
- `links.py` checks internal Markdown links and heading anchors. It also runs
  inside `verify.py`.
- `languages.py` and `line_counts.py` generate and check repository reports.
- `capture_evidence.py` boots the ISO in QEMU and saves a genuine framebuffer
  PNG with the QEMU monitor `screendump` command. It is a helper script, not a
  `cli.py` command.
- `test_links.py` and `test_build.py` hold shared-tooling tests.

Run the Python tests with `python -m unittest discover -s core -p 'test_*.py'`.

[Back to top](#shared-python-tooling)
