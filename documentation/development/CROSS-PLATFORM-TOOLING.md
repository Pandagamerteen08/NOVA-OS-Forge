# NOVA OS Cross-Platform Development Tooling

**Status:** Implemented in `core/` with platform launchers in `scripts/unix/`
and `scripts/windows/`.
**Last updated:** 2026-12-17

## 1. Why one implementation

NOVA OS runs on Windows, Linux, Unix, and macOS development hosts.
Four separate copies of the build, test and verification logic would drift.
The repository therefore uses one Python implementation with a thin entry
point per shell.

```text
scripts/
  unix/
    nova.sh         Linux, Unix, and macOS entry point
  windows/
    nova.ps1        Windows entry point
core/
  cli.py            command dispatcher and help text
  project.py        paths, host detection, tool discovery, subprocess, optional report buffer
  build.py          kernel build, ISO generation, validation, promotion
  check.py          host and freestanding cargo check
  clean.py          safe removal of disposable staging, Python bytecode cache and legacy logs; --include-target also removes Cargo output
  environment.py    host, payload and source checks
  format.py         formatting check or fix
  badges.py         custom NOVA badge generator, checker and GitHub refresh
  links.py          internal Markdown link and heading-anchor checker
  media.py          visual-only media asset, index and reference validation
  test.py           host-side workspace tests
  test_boot.py      QEMU boot test and serial marker checks
  verify.py         repository structure and reference checks
  vm.py             graphical QEMU session
  test_build.py     shared build tooling tests
  test_badges.py    custom badge generator, state mapping and SVG safety tests
  test_language_classification.py  .gitattributes language classification tests
  test_links.py     link-checker tests
  test_media.py     media validation tests
  test_reporting.py log-free reporting, validation-record and clean tests
  boot_markers.json the required serial markers, shared by both harnesses
  capture_evidence.py QEMU boot and genuine framebuffer capture helper
```

The Windows scripts are in `scripts/windows/`. They are thin launchers over
the shared Python CLI: `nova.ps1` discovers Python, and the task scripts
forward their arguments and exit code to `nova.ps1` or the shared CLI. The
former read-only `report` toolchain command, its launchers and its dedicated
tests were removed; `nova env` and build metadata already cover host toolchain
checks.

## 2. Why Python

- It is present on macOS (with the command-line tools), on Linux and on
  FreeBSD once installed. Windows developers install it once.
- The standard library covers paths, hashing, subprocess argument lists and
  temporary files. No third-party package is used.
- The project already lists Python as a host-side automation language and as
  not being a kernel dependency. See the [language index](../languages/README.md)
  and the [language and toolchain plan](LANGUAGE-AND-TOOLCHAIN-PLAN.md).
- A Rust host tool would need a separate build before it could build the
  kernel, which adds a bootstrap step and another failure mode.

The cost is that Python 3.8 or newer is a new host prerequisite.
`CONTRIBUTING.md` states it, and `nova env` reports a clear error when it is
missing. Both entry points test each candidate interpreter before use, so a
Windows Store `python3` alias cannot mask a working `python` installation.

## 3. Entry points and commands

| Task | Linux, Unix, and macOS | Windows |
| --- | --- | --- |
| Environment check | `sh scripts/unix/nova.sh env` | `.\scripts\windows\nova.ps1 env` |
| Workspace check | `sh scripts/unix/nova.sh check` | `.\scripts\windows\nova.ps1 check` |
| Workspace tests | `sh scripts/unix/nova.sh test` | `.\scripts\windows\nova.ps1 test` |
| Formatting | `sh scripts/unix/nova.sh format` | `.\scripts\windows\nova.ps1 format` |
| ISO build (single-entry production image) | `sh scripts/unix/nova.sh build` | `.\scripts\windows\nova.ps1 build` |
| QEMU boot suite | `sh scripts/unix/nova.sh boot-test --all` | `.\scripts\windows\nova.ps1 boot-test --all` |
| Known-good promotion | `sh scripts/unix/nova.sh promote-known-good` | `.\scripts\windows\nova.ps1 promote-known-good` |
| Graphical VM | `sh scripts/unix/nova.sh vm` | `.\scripts\windows\nova.ps1 vm` |
| Structure verification | `sh scripts/unix/nova.sh verify` | `.\scripts\windows\nova.ps1 verify` |
| Link and anchor check | `sh scripts/unix/nova.sh links` | `.\scripts\windows\nova.ps1 links` |
| Custom badge and language panel check | `sh scripts/unix/nova.sh badges --check` | `.\scripts\windows\nova.ps1 badges --check` |
| Safe clean | `sh scripts/unix/nova.sh clean` (add `--include-target` for Cargo output) | `.\scripts\windows\nova.ps1 clean` (add `--include-target` for Cargo output) |

VS Code tasks in `.vscode/tasks.json` use the POSIX entry point by default and
a PowerShell override for Windows. VS Code reports FreeBSD as Linux, so the
default covers FreeBSD as well.

## 4. Safety rules kept by the shared build

- Formatting is checked before the kernel is built.
- A failed build never replaces `build/candidate/nova-os-uefi-candidate.iso`.
- The previous candidate is copied to `nova-os-uefi-previous.iso` before a
  new candidate is promoted.
- `build/known-good/` is never written by a build or a boot test.
- Promotion requires matching boot-test evidence and preserves the old
  known-good before replacing it.
- The tracked Limine and OVMF files are read-only inputs. A boot test copies
  `tools/ovmf/x64/vars.fd` to a temporary file and deletes the copy.
- Builds reuse the existing `target/` directory. `clean` removes disposable
  staging, `core/__pycache__` and legacy generated logs/reports by default
  while preserving candidate/known-good ISOs, checksums, manifests, validation
  records, previous backups and OVMF variables. `clean --include-target`
  (the shared CLI flag) also removes `target/` and `devtools/target/`. It
  refuses paths outside the repository and never removes the build directory
  itself.
- Routine diagnostics use terminal output or per-run system-temp files that
  are cleaned after the run. `build` and `promote-known-good` accept an optional
  `--report PATH`; `boot-test` accepts `--report-dir DIR` and prints serial/QEMU
  tails on failure; `vm` streams serial or accepts `--serial-log PATH`; capture
  defaults to a temporary serial log with `--serial-log PATH` as opt-in. The
  one machine-readable validation record is
  `build/candidate/nova-os-uefi-candidate.validation.json`.

## 5. Platform differences

The shared code contains no shell pipelines. Platform tool locations are
documented fallbacks, not assumptions: a tool on `PATH` always wins. The
differences are limited to:

| Area | Windows | macOS | Linux | FreeBSD |
| --- | --- | --- | --- | --- |
| Entry point | `nova.ps1` | `scripts/unix/nova.sh` | `scripts/unix/nova.sh` | `scripts/unix/nova.sh` |
| xorriso lookup | PATH, then `C:\msys64\usr\bin` | PATH, then Homebrew paths | PATH, then `/usr/bin` | PATH, then `/usr/local/bin` |
| QEMU lookup | PATH, then Program Files | PATH, then Homebrew paths | PATH | PATH, then `/usr/local/bin` |
| OVMF | tracked in `tools/` | tracked | tracked | tracked |
| Python command | `python3`, `python`, then `py -3` | `python3` | `python3` | `python3` |

Every host uses the OVMF payloads that the repository tracks, so the firmware
is the same everywhere.

The table records fallbacks, not requirements. `nova env` prints the resolved
path and the version each tool reports, so a tool that exists but cannot start
is reported before a build. On Windows it also reports when MSYS2 still lists
the xorriso package even though its files are missing.

## 6. FreeBSD

FreeBSD is a separate operating system, not a Linux distribution. The POSIX
entry point runs under `/bin/sh` and the Python code uses `pathlib`, so no
GNU-specific utility is required.

FreeBSD needs Python 3 and the QEMU and xorriso packages installed. GitHub
has no native FreeBSD runner. The workflow therefore has an advisory job that
runs the structure and tooling checks inside a FreeBSD VM. It does not prove a
Rust build or a QEMU boot on FreeBSD. A native FreeBSD host must confirm
those before this document claims support.

## 7. Continuous integration

`.github/workflows/rust-check.yml` has six jobs:

1. **Host checks on Windows, Ubuntu and macOS** (three jobs): tooling syntax
   and help, formatting, host and freestanding checks, workspace tests,
   `nova verify`, `nova links`, `nova badges --check` and shared-tooling
   tests. Ubuntu also runs Markdown lint.
   Clippy runs on the host workspace, the freestanding workspace and the
   `block-test`, `exception-test`, `page-fault-test` and `storage-probe-test`
   kernel features.
2. **QEMU boot validation (Windows)**: builds the production ISO (single
   `NOVA OS` entry and normal kernel) and runs the full seven-test QEMU suite
   with the shared Python harness and marker file. Normal, driver and DMA boot
   the production ISO; storage_probe, exception, page_fault and block build and
   boot isolated temporary diagnostic images outside the repository.
3. **QEMU boot validation (Linux)**: the same production build and seven-test
   suite with `xorriso` and QEMU installed.
4. **FreeBSD tooling check (advisory)**: `continue-on-error: true`; runs
   Python syntax, help, link and structure checks inside a FreeBSD VM only.

The x86-64 freestanding kernel is always checked with `x86_64-unknown-none`.
Host compilation is not a substitute for that check.

A separate `NOVA Custom Badges` workflow refreshes the custom NOVA SVG badges
from the GitHub API, checks them and commits only changed badge files to
`main` with `[skip ci]`. It uses only the built-in token and has no push
trigger, so it cannot loop. The custom badge guide is
[assets/badges/README.md](../../assets/badges/README.md).

## 8. Known limits

- The FreeBSD path is not confirmed on native hardware.
- CI evidence applies only to the commit that the run tested. Check the six
  job results for the exact commit under test; no earlier run proves a later
  change. Implementation commit `1e72a6b` passed run `49893573628` with all six
  jobs successful; later commits have their own tracked runs. The historical
  clean candidate from `2080ca0` passed the then-defined six-entry QEMU suite;
  the 2026-12-17 stabilization commit `606de54701898a11af4f5f0883afc753a04b5429`
  defines the seven-test suite, and its clean candidate (10,110,976 bytes,
  SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`,
  `source_dirty: false`) passed all seven tests. CI results for the pushed commit
  are checked in GitHub Actions and recorded in
  [PROJECT-STATUS.md](../../PROJECT-STATUS.md) and
  [EVIDENCE-INDEX](../reports/EVIDENCE-INDEX.md).
- macOS is validated for host checks only. A macOS QEMU boot job was not
  added, because nested virtualisation on macOS runners is less reliable.
- The Windows task scripts are thin wrappers over the shared CLI; Windows
  host/QEMU CI exercises that path. Host-native discovery of Python remains in
  `nova.ps1`.
- The boot markers have one manifest: both harnesses read
  `core/boot_markers.json`, and `nova verify` rejects a manifest that is
  missing, malformed or ignored by a harness.

[Back to top](#nova-os-cross-platform-development-tooling)
