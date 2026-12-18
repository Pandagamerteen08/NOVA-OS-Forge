# Python

## Language name

Python.

## Current status

Implemented and supported as host-side development tooling. Python is not used
in the kernel, the boot image, the Terminal or the NOVA user-space runtime.

## Intended role in NOVA

Python implements the shared host tooling in `core/`: command-line dispatch,
ISO build orchestration, host and QEMU test harnesses, repository verification,
link checks, evidence capture, environment reporting and related
developer utilities. The POSIX shell and Windows PowerShell launchers delegate
to the same Python implementation.

## Required or optional

Optional for a person who only uses prebuilt artifacts, but required to run
the repository's documented host tooling and validation commands. Python is
not a kernel or runtime dependency and must not become one.

## Toolchain and compiler requirements

Python 3 with the standard library only. The host tooling is designed to run
without third-party Python packages. The CI matrix and development workflow use
the Python 3 available on Windows, Linux and macOS hosts. FreeBSD runs the
Python tooling and repository checks in a blocking FreeBSD VM CI job, but a
native FreeBSD Rust build and QEMU boot are not validated. No compiler is
required for Python itself.

## Build integration

Python is not compiled into the ISO. `core/cli.py` and the platform launchers
invoke external build tools such as Cargo, the boot-image tooling and QEMU.
Generated reports and build artifacts stay outside the bootable image; the ISO
build allowlist enforces that boundary.

## Runtime requirements

A host Python 3 interpreter on the development machine or CI runner. NOVA has
no Python interpreter in the kernel or user space. Python tools must stay
optional host automation and must not be required by the OS at runtime.

## Interoperability with other languages

Python coordinates Rust builds and tests, shell/PowerShell launchers, QEMU and
the repository's own tools through subprocesses and file formats. It has no
FFI or embedded-runtime interface to the kernel. JSON, Markdown and plain text
are used for data and reports, not as an extension mechanism into NOVA.

## Plugin integration

Python plugin integration is not applicable. Host tooling uses repository
modules and command entry points; NOVA has no plugin system.

## Testing and validation

The Python tooling is checked with `python -m compileall`, command-line help
checks, `python -m unittest discover -s core -p 'test_*.py'`, repository
verification, link checks and the six host/CI jobs. New
tooling changes need focused Python tests and must preserve standard-library
only operation.

## Current limitations

Python is host-only and has no access to NOVA kernel internals except through
the same repository files and QEMU/serial evidence used by other host tools. It
is not a user-space scripting language for NOVA. There is no Python runtime,
package ecosystem, sandbox or host API inside NOVA.

## Upgrade criteria

Python is already supported for host tooling. Any proposal to use Python inside
NOVA (for example a user-space scripting runtime) requires a separate approved
architecture decision covering an interpreter/runtime, sandbox, allocator,
process boundary, host API, security model, testing and documentation. It must
not be added to the kernel merely because host tooling uses Python.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
