# PowerShell

## Language name

PowerShell.

## Current status

Implemented and supported as Windows host tooling. PowerShell is not used in
the kernel, ISO image, Terminal or NOVA user-space runtime.

## Intended role in NOVA

PowerShell scripts in `scripts/windows/` provide the Windows entry points and
convenience launchers for building, testing, checking the environment,
formatting, running QEMU, verifying the project and cleaning disposable build
directories; `nova env` and build metadata report host toolchains. `nova.ps1` discovers Python and
forwards to the shared `core/cli.py`; all other Windows scripts are thin
wrappers over `nova.ps1` and the shared Python tooling. No task logic is
duplicated in PowerShell.

## Required or optional

Optional host automation. The repository's core commands are implemented in
Python; the Windows PowerShell scripts are the documented Windows-host
launcher interface. They are not required at NOVA runtime or for a non-Windows
host.

## Toolchain and compiler requirements

PowerShell on a Windows development host or Windows CI runner. No compiler or
PowerShell runtime is included in NOVA. Scripts must remain compatible with the
Windows PowerShell environment used by the repository and must not add
third-party modules as hidden dependencies.

## Build integration

PowerShell scripts are host launchers only. They forward arguments and exit
codes to `nova.ps1` and the shared Python CLI and do not enter the ISO. The ISO
staging allowlist verifies that host scripts and documentation stay out of the
bootable image.

## Runtime requirements

A Windows host with PowerShell and the required development tools (Python,
Rust toolchain and, for QEMU work, QEMU/OVMF). No PowerShell runtime exists in
NOVA user space.

## Interoperability with other languages

PowerShell calls the shared Python CLI and external host tools, and passes
paths and arguments to them. It does not link with Rust or kernel code. Host
automation reuses the same Python core rather than duplicating logic in
PowerShell.

## Plugin integration

Not applicable. Host scripts use the repository's Python modules and commands;
NOVA has no plugin mechanism.

## Testing and validation

Repository verification checks the required Windows script paths and launcher
placement. The Windows CI host and QEMU jobs exercise the shared Python tooling
that the PowerShell launchers wrap. There is no separate PowerShell unit-test
suite; changes to launcher behavior need a Windows host or workflow check
before being described as verified.

## Current limitations

Windows-only host tooling. Linux and macOS use the POSIX shell entry points.
PowerShell is not a NOVA command language or scripting runtime; the native
Terminal is not PowerShell. No Windows packaging, installer or PowerShell
remoting support exists.

## Upgrade criteria

PowerShell is already supported for Windows host automation. Expanding its role
or adding a new dependency requires a tested Windows workflow, updates to the
launcher documentation and repository verification, and owner approval for any
new external requirement. It must not become a NOVA runtime dependency.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
