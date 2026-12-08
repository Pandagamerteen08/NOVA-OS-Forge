# NOVA OS Development Workflow

## Host environment

The initial development host is Windows 11 with Visual Studio Code. Rust,
Git, QEMU, and the required build tools will be installed and configured
separately.

## Suggested workflow

1. Make a focused change.
2. Format Rust code with `cargo fmt`.
3. Run `cargo check` for the relevant workspace.
4. Run tests that cover the change.
5. Inspect generated artifacts before committing.
6. Record architectural changes in documentation.
7. Test boot changes in QEMU before physical hardware.

## Build scripts

Scripts in `Scripts/` are host-side convenience tools. They must explain what
they do and must not silently modify physical disks.

## Git

Git initialization and GitHub connection are intentionally separate manual
steps. Review `.gitignore` and inspect staged files before the first commit.

## Third-party code

Do not copy source code, binaries, assets, or documentation into the project
without recording origin, license, and required notices.