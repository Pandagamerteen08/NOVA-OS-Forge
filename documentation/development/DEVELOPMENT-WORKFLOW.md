# NOVA OS Development Workflow

## Host environment

The initial development host is Windows 11 with Visual Studio Code. The Rust
stable toolchain must include `rustfmt`, `clippy`, and the
`x86_64-unknown-none` target. Install Git and QEMU for Windows. NASM, LLVM,
CMake, Python, .NET, MSYS2, and xorriso are optional until a subsystem or build
step requires them. See [`../../tools/README.md`](../../tools/README.md) for
the expected local tool layout and firmware sources.

## Suggested workflow

1. Make a focused change.
2. Check formatting with `cargo fmt --all -- --check`.
3. Check the workspace for the Windows host and `x86_64-unknown-none` target.
4. Run tests that cover the change once tests exist.
5. Inspect generated artifacts before committing.
6. Record architectural changes in documentation.
7. Test boot changes in QEMU before physical hardware.

The exact command set, commit rules and definition of done are in
[`REPOSITORY-AND-ENGINEERING-STANDARDS.md`](REPOSITORY-AND-ENGINEERING-STANDARDS.md).

## Build scripts

Scripts in `scripts/` are host-side convenience tools. They must explain what
they do and must not silently modify physical disks.

## Git

This checkout is already a Git repository connected to GitHub. In any new
checkout, verify the active branch and remote with `git status --short --branch`
and `git remote -v`. Review `.gitignore` and inspect staged files before
committing.

## Third-party code

Do not copy source code, binaries, assets, or documentation into the project
without recording origin, license, and required notices.
