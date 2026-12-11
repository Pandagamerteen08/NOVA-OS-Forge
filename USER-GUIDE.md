# NOVA OS User Guide

## What you can use today

NOVA OS is suitable only for development, source review and QEMU experiments.
It can boot in QEMU with OVMF, report serial diagnostics and verify the
implemented memory and graphics baseline.

It is not a daily-use desktop, a general-purpose Unix-like system or a stable
physical-hardware installation.

## Host setup

Install Rust through `rustup`, Python 3, `xorriso` and QEMU. Follow
[CONTRIBUTING.md](CONTRIBUTING.md) for host-specific commands.

## Run a build

POSIX hosts:

```sh
sh scripts/nova env
sh scripts/nova build
sh scripts/nova boot-test
```

Windows:

```powershell
.\scripts\nova.ps1 env
.\scripts\nova.ps1 build
.\scripts\nova.ps1 boot-test
```

## Current limitations

There is no supported storage stack, desktop, native application ecosystem,
scheduler, operational interrupt subsystem, general-purpose networking stack,
or physical-hardware compatibility.

Do not use NOVA OS on a drive or physical machine containing data you cannot
lose.

## Getting help

Use [SUPPORT.md](SUPPORT.md), the issue templates and
[SECURITY.md](SECURITY.md). Include the commit, host, commands and serial log.
