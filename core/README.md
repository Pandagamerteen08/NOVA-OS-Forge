# Shared Python tooling

This folder holds the Python implementation used by both platform folders:

- `scripts/unix/` for Linux, Unix, and macOS
- `scripts/windows/` for Windows

There is one copy. Do not copy it into either platform folder.

The entry point is `cli.py`. The platform scripts call it and pass the task name.

[Back to top](#shared-python-tooling)
