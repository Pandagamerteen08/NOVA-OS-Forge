# Contributing to NOVA OS

Questions and support: open a GitHub issue. Security problems follow
[SECURITY.md](SECURITY.md).

**Status:** Active. This guide describes the repository as it exists now.
NOVA OS is experimental and has one maintainer.

## Before you start

Read the project documents first:

- [`AGENTS.md`](AGENTS.md) for the durable instructions that every contributor
  and AI coding agent must follow (read it directly if your tool does not load
  it automatically).
- [`README.md`](README.md) for the current state.
- [`PROJECT-STATUS.md`](PROJECT-STATUS.md) for the implementation snapshot.
- [`documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md`](documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md)
  for the enforced rules.
- [`documentation/storage/GPT.md`](documentation/storage/GPT.md) for the
  read-only GPT contract and its limits.
- [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) for expected behaviour.
- [`documentation/development/AI-ASSISTED-ENGINEERING.md`](documentation/development/AI-ASSISTED-ENGINEERING.md)
  for AI-assisted roles, review, approval gates and evidence rules.

For a large change, open an issue before you write code. Explain the problem,
the design you propose, and what you will not change.

## Supported development hosts

| Host | Status |
| --- | --- |
| Windows 10 and 11 | Primary host. The Windows scripts are in `scripts/windows/`. |
| macOS on Apple silicon and Intel | Shared tooling provided. CI covers the host checks. |
| Linux (Ubuntu, Debian, Fedora, Arch and others) | Shared tooling provided. CI covers the host checks. |
| FreeBSD | Shared tooling provided; CI runs Python tooling and repository checks inside a FreeBSD VM. Not confirmed on a native FreeBSD host, and no native FreeBSD Rust build or QEMU boot is claimed. |

The development host is not the target. Every host builds the kernel for
`x86_64-unknown-none`. Building on macOS does not make NOVA a macOS program.

An optional Linux development container is under evaluation only; no
`.devcontainer/` configuration is committed. See
[`documentation/development/DEV-CONTAINER-EVALUATION.md`](documentation/development/DEV-CONTAINER-EVALUATION.md)
for the proposal and open approval questions.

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
The README mark is tracked in `assets/branding/`; it is not copied into the ISO.

## Commands

One implementation runs on every host. The entry point selects the shell.

| Task | Linux, Unix, and macOS | Windows |
| --- | --- | --- |
| Check the environment | `sh scripts/unix/nova.sh env` | `.\scripts\windows\nova.ps1 env` |
| Check the workspace | `sh scripts/unix/nova.sh check` | `.\scripts\windows\nova.ps1 check` |
| Run workspace tests | `sh scripts/unix/nova.sh test` | `.\scripts\windows\nova.ps1 test` |
| Check formatting | `sh scripts/unix/nova.sh format` | `.\scripts\windows\nova.ps1 format` |
| Build the ISO | `sh scripts/unix/nova.sh build` | `.\scripts\windows\nova.ps1 build` |
| Run the QEMU boot suite | `sh scripts/unix/nova.sh boot-test --all` | `.\scripts\windows\nova.ps1 boot-test --all` |
| Open the graphical VM | `sh scripts/unix/nova.sh vm` | `.\scripts\windows\nova.ps1 vm` |
| Verify the repository | `sh scripts/unix/nova.sh verify` | `.\scripts\windows\nova.ps1 verify` |
| Clean staging | `sh scripts/unix/nova.sh clean` | `.\scripts\windows\nova.ps1 clean` |

Add `--preview` to `clean` to see what it would remove, and
`--include-target` to also remove `target/` and `devtools/target/`. Add `--fix`
to `format` to rewrite the sources.

The Windows scripts are in `scripts/windows/`. VS Code
tasks select the correct entry point for the host automatically.

## Build and test

1. Check the environment: `sh scripts/unix/nova.sh env`.
2. Build the production-format testing ISO: `sh scripts/unix/nova.sh build`.
   The result is `build/testing/nova-os-uefi-candidate.iso` with a SHA-256
   file, manifest and one auto-booting Limine entry named `NOVA OS` with the
   normal kernel. The build packages only the allowlisted boot files and
   runtime assets. `build/production/` is reserved for an owner-approved
   production release and currently has no ISO.
3. Run all eight QEMU tests: `sh scripts/unix/nova.sh boot-test --all`. The
   command runs `normal`, `storage_probe`, `storage_write`, `exception`,
   `page_fault`, `block`, `driver` and `dma` sequentially. Normal, driver and
   DMA use the production ISO; the five diagnostic tests build temporary
   single-entry images outside the repository and remove them. The
   storage-probe, storage-write and block diagnostics use disposable disks.
4. Run the host tests: `sh scripts/unix/nova.sh test`.
5. Optionally remove disposable caches with `clean` or `clean --include-target`;
   candidate and known-good artifacts and validation evidence are preserved.

A failed build never removes the previous testing candidate ISO, which is
rotated to `build/testing/nova-os-uefi-previous.iso`. The known-good ISOs in
`build/known good ISO/` and the OVMF variable store are never written by a
build or a test. Candidate verification, SHA-256 commands, promotion criteria
and rollback are defined in
[`documentation/development/ISO-ARTIFACT-MANAGEMENT.md`](documentation/development/ISO-ARTIFACT-MANAGEMENT.md).
Promotion needs explicit owner approval.

## Formatting

Run `sh scripts/unix/nova.sh format`. Rust formatting is part of the build gate. A
change with unformatted Rust fails CI.

Markdown files use the tracked `.markdownlint-cli2.jsonc` configuration. With
Node.js and npx available, run `npx --yes markdownlint-cli2@0.24.2`. CI runs this
check on Ubuntu.

## Contribution workflow

1. Work directly on `main`. Do not create another branch unless the owner
   explicitly approves one (decision D-111).
2. Make one coherent change. Do not mix unrelated work.
3. Run the smallest set of checks that covers the change.
4. Commit with a conventional prefix: `feat:`, `fix:`, `docs:`, `refactor:`,
   `test:`, `build:` or `chore:`. Describe what changed, why, what you tested,
   and what you could not test.
5. Push the validated commit directly to `main` (or let the owner or
   coordinator push when they assigned that action). Do not open a pull
   request as an automatic workflow requirement.

## Review expectations

- The change matches its description and touches no unrelated file.
- Formatting, compilation, Clippy and tests pass for the host and for
  `x86_64-unknown-none`.
- `sh scripts/unix/nova.sh verify` passes.
- Protected paths are unchanged: `tools/`, `licenses/`, `LICENSE`,
  `Cargo.lock` unless a dependency change is intended.
- The report of the change lists each check as PASS, FAIL or NOT RUN. Do not
  report NOT RUN as PASS.

## Commit expectations

The subject line says what changed. The body says why. Do not commit build
output, credentials, editor state, or generated reports. Do not force-push.

## Reporting bugs

Open a GitHub issue. Include:

- The commit you tested.
- Your host operating system and version.
- The QEMU and `xorriso` versions.
- The commands you ran and their output.
- The serial or QEMU diagnostics printed by `boot-test` on failure (or files from an explicit `nova boot-test --report-dir DIR` run) when the problem is a boot test.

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

## AI-assisted contributions

AI-generated code and documentation follow the same rules as manually written
work. Read [`AGENTS.md`](AGENTS.md) and
[`documentation/development/AI-ASSISTED-ENGINEERING.md`](documentation/development/AI-ASSISTED-ENGINEERING.md).
Use one owner per file, keep parallel work independent, obtain independent
review for meaningful changes and report only checks that actually ran. Agent
count or generated volume is not evidence of quality.

## Licensing of contributions

By contributing, you agree that your contribution is licensed under the terms
in [`LICENSES.md`](LICENSES.md): GPL-3.0-or-later for software, and CC BY 4.0
for documentation and original artwork. Do not add third-party code or artwork
without recording its origin, licence and notices in
[`third-party/INVENTORY.md`](third-party/INVENTORY.md).

[Back to top](#contributing-to-nova-os)
