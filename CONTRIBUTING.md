# Contributing to NOVA OS

Questions and support: open a GitHub issue. Security problems follow
[SECURITY.md](SECURITY.md).

**Status:** Active. This guide describes the repository as it exists now.
NOVA OS is experimental and has one maintainer.

## Before you start

Read the project documents first:

- [`README.md`](README.md) for the current state.
- [`PROJECT-STATUS.md`](PROJECT-STATUS.md) for the implementation snapshot.
- [`documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md`](documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md)
  for the enforced rules.
- [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) for expected behaviour.

For a large change, open an issue before you write code. Explain the problem,
the design you propose, and what you will not change.

## Supported development hosts

| Host | Status |
| --- | --- |
| Windows 10 and 11 | Primary host. The original PowerShell scripts remain available. |
| macOS on Apple silicon and Intel | Shared tooling provided. Validated by CI for the host checks. |
| Linux (Ubuntu, Debian, Fedora, Arch and others) | Shared tooling provided. Validated by CI for the host checks. |
| FreeBSD | Shared tooling provided. Not confirmed on a native FreeBSD host. |

The development host is not the target. Every host builds the kernel for
`x86_64-unknown-none`. Building on macOS does not make NOVA a macOS program.

## Required tools

Every host needs:

- Python 3.8 or newer, standard library only. No package installation is needed.
- `rustup` with the stable toolchain. [`rust-toolchain.toml`](rust-toolchain.toml)
  adds `rustfmt`, `clippy` and the `x86_64-unknown-none` target on first use.
- `xorriso`, to generate the ISO.
- QEMU with `qemu-system-x86_64`, to run the virtual machine.

Install `xorriso` and QEMU with the package manager of your host:

| Host | Example |
| --- | --- |
| Windows | MSYS2: `pacman -S xorriso`; QEMU from the QEMU project installer. |
| macOS | `brew install xorriso qemu` |
| Debian, Ubuntu | `sudo apt install xorriso qemu-system-x86` |
| Fedora | `sudo dnf install xorriso qemu-system-x86` |
| Arch Linux | `sudo pacman -S libisoburn qemu-system-x86` |
| FreeBSD | `pkg install python3`, then install QEMU and xorriso. Use `pkg search` to confirm the package names. |

The OVMF firmware and the Limine bootloader payloads are tracked in
`tools/`. Do not download replacements, and do not modify the tracked copies.

## Commands

One implementation runs on every host. The entry point selects the shell.

| Task | macOS, Linux, FreeBSD | Windows |
| --- | --- | --- |
| Check the environment | `sh scripts/nova env` | `.\scripts\nova.ps1 env` |
| Check the workspace | `sh scripts/nova check` | `.\scripts\nova.ps1 check` |
| Run workspace tests | `sh scripts/nova test` | `.\scripts\nova.ps1 test` |
| Check formatting | `sh scripts/nova format` | `.\scripts\nova.ps1 format` |
| Build the ISO | `sh scripts/nova build` | `.\scripts\nova.ps1 build` |
| Run the QEMU boot test | `sh scripts/nova boot-test` | `.\scripts\nova.ps1 boot-test` |
| Open the graphical VM | `sh scripts/nova vm` | `.\scripts\nova.ps1 vm` |
| Verify the repository | `sh scripts/nova verify` | `.\scripts\nova.ps1 verify` |
| Report installed tools | `sh scripts/nova report` | `.\scripts\nova.ps1 report` |
| Clean staging | `sh scripts/nova clean` | `.\scripts\nova.ps1 clean` |

Add `--preview` to `clean` to see what it would remove. Add `--fix` to
`format` to rewrite the sources.

The original PowerShell scripts in `scripts/` still work on Windows. VS Code
tasks select the correct entry point for the host automatically.

## Build and test

1. Check the environment: `sh scripts/nova env`.
2. Build the consolidated ISO: `sh scripts/nova build`. The result is
   `build/candidate/nova-os-uefi-candidate.iso` with a SHA-256 file and four
   Limine menu entries.
3. Boot all required entries: `sh scripts/nova boot-test --all`. The command
   checks the normal, exception, page-fault and block entries, plus the driver
   and DMA checks, from the same ISO.
4. Run the host tests: `sh scripts/nova test`.

A failed build never removes the previous candidate ISO. The known-good ISO
in `build/known-good/` and the OVMF variable store are never written by a
build or a test.

## Formatting

Run `sh scripts/nova format`. Rust formatting is part of the build gate. A
pull request with unformatted Rust fails CI.

## Contribution workflow

1. Create a branch from `main`. Use a name such as `feat/pci-ecam` or
   `fix/graphics-clip`.
2. Make one coherent change. Do not mix unrelated work.
3. Run the smallest set of checks that covers the change.
4. Commit with a conventional prefix: `feat:`, `fix:`, `docs:`, `refactor:`,
   `test:`, `build:` or `chore:`.
5. Open a pull request against `main`. Describe what changed, why, what you
   tested, and what you could not test.

## Pull request expectations

- The change matches its description and touches no unrelated file.
- Formatting, compilation, Clippy and tests pass for the host and for
  `x86_64-unknown-none`.
- `sh scripts/nova verify` passes.
- Protected paths are unchanged: `tools/`, `licenses/`, `LICENSE`,
  `Cargo.lock` unless a dependency change is intended.
- The pull request reports each check as PASS, FAIL or NOT RUN. Do not report
  NOT RUN as PASS.

## Commit expectations

The subject line says what changed. The body says why. Do not commit build
output, credentials, editor state, or generated reports. Do not force-push a
branch that other people reviewed.

## Reporting bugs

Open a GitHub issue. Include:

- The commit you tested.
- Your host operating system and version.
- The QEMU and `xorriso` versions.
- The commands you ran and their output.
- The serial log from `build/reports/qemu/` when the problem is a boot test.

For a security problem, follow [`SECURITY.md`](SECURITY.md) instead. Do not
open a public issue.

## Proposing an architectural change

Architecture decisions are recorded in
[`documentation/development/NOVA-OS-PROJECT-DECISIONS.md`](documentation/development/NOVA-OS-PROJECT-DECISIONS.md).

To propose a change:

1. Open an issue that states the current design and its limitation.
2. Describe the proposed design and the alternatives.
3. State the effect on x86-64, on the boot path and on future ports.
4. Wait for the owner's decision before you write a large implementation.

Do not change the bootloader, the boot architecture or the x86-64-first
direction without the owner's approval.

## Licensing of contributions

By contributing, you agree that your contribution is licensed under the terms
in [`LICENSES.md`](LICENSES.md): GPL-3.0-or-later for software and CC BY 4.0
for documentation. Do not add third-party code without recording its origin,
licence and notices in [`third-party/INVENTORY.md`](third-party/INVENTORY.md).
