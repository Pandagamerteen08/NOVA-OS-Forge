# Shell

## Language name

Shell (POSIX shell scripts).

## Current status

Implemented and supported as POSIX host tooling. Shell is not implemented as
a NOVA kernel or user-space scripting language, and the native NOVA Terminal is
not Bash, POSIX shell or a Linux shell clone.

## Intended role in NOVA

Shell scripts in `scripts/unix/` provide POSIX entry points and helper commands
for building, testing, checking the workspace, formatting, running QEMU,
verifying the repository and cleaning disposable build directories; `nova env`
and build metadata report host toolchains. Most delegate to `nova.sh` and the shared Python tooling in
`core/`; `run-host-checks.sh` invokes Cargo, Python and Git directly for the
host gate, and `check-all.sh` orchestrates `run-host-checks.sh` and the
repository checks.

## Required or optional

Optional host automation. The shared Python implementation is the core tooling;
POSIX shell scripts are the documented Linux, Unix and macOS launcher interface.
They are not required at NOVA runtime and are not part of the kernel or ISO.

## Toolchain and compiler requirements

A POSIX-compatible `/bin/sh` and the host development tools used by the shared
Python tooling. No shell runtime is included in NOVA. Scripts should stay
portable across POSIX hosts and avoid unnecessary Bash-only extensions unless
the build explicitly requires and documents them.

## Build integration

Shell scripts are host launchers and host-check orchestration only. They call
`core/cli.py` and external host tools and do not enter the ISO. The build
allowlist keeps scripts and documentation outside the bootable image.

## Runtime requirements

A POSIX host shell. NOVA has no POSIX shell runtime, no script loader and no
filesystem or pipe shell commands in the Terminal. The Terminal's native
command language is a separate NOVA interface.

## Interoperability with other languages

Shell passes arguments and file paths to Python, Cargo, QEMU and other host
tools. It has no FFI, embedding or runtime interface to Rust/kernel code. Future
host automation should extend the shared Python commands instead of duplicating
their behavior in shell.

## Plugin integration

Not applicable. There is no shell plugin or extension mechanism in NOVA.

## Testing and validation

Repository verification checks the required script paths and platform launcher
placement. The POSIX host jobs use the shared Python tooling, and the scripts
in `scripts/unix/` are the documented entry points for the same commands.
There is no shell unit-test suite; launcher changes need a POSIX shell or CI
check before being described as verified.

## Current limitations

Host-only tooling with no shell in the NOVA user space. The native Terminal
supports a bounded set of built-in commands only: no pipes, redirection,
variables, scripts, background jobs, external command loading or filesystem
commands. `.gitattributes` recognizes Shell for classification; that does not
mean NOVA implements a shell language.

## Upgrade criteria

Shell is already supported for POSIX host automation. Any proposal to add a
scripting shell to NOVA would be a separate approved user-space language and
runtime decision requiring a design, sandbox/security model, bounded execution,
tests and documentation. Host template changes need POSIX-host verification.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
