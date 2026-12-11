# Development Infrastructure Audit - 2026-12-11

**Scope:** the `main` branch of the GitHub repository at commit
`63e95b79`. The local working copy on the owner's computer was not available
and was not inspected. This audit does not claim that the GitHub tree matches
that local tree.

## 1. Inventory of the existing scripts

All ten scripts were read in full before any shared code was written.

| Script | Inputs | Main work | Output | Exit code |
| --- | --- | --- | --- | --- |
| `Build-NOVA.ps1` | none | Format gate, kernel build, ISO staging, `xorriso`, ISO9660 and El Torito validation, checksum, promotion, transcript | `build/candidate/nova-os-uefi-candidate.iso`, `.sha256`, report | 0 pass, 1 fail |
| `Check-Environment.ps1` | none | Cargo, rustc, rustup, target, components, xorriso, QEMU, payloads, source files | Console report | 0 pass, 1 fail |
| `Check-Workspace.ps1` | none | `cargo check --workspace --exclude nova-kernel`, then `--target x86_64-unknown-none` | Console report | 1 on failure |
| `Clean.ps1` | `-IncludeTarget`, `-IncludeReports`, `-Preview` | Removes staging and temporary ISOs only | Console report | 0 |
| `Format.ps1` | `-Fix` | `cargo fmt --all` or `--check` | Console report | 0, or cargo exit code |
| `Report-Toolchains.ps1` | none | Reports required, optional and unrelated toolchains | Console report | always 0 |
| `Run-NOVA-VM.ps1` | none | Graphical QEMU session with a temporary OVMF variable store | Serial log in `build/reports/qemu` | 0 (QEMU exit code printed) |
| `Test-NOVA.ps1` | `-IsoPath`, `-TimeoutSeconds`, `-ExceptionTest` | QEMU boot, serial markers, PCI inventory | `build/reports/qemu/boot-*.log`, `latest-boot.log` | 0 pass, 1 fail |
| `Test.ps1` | none | `cargo test --workspace` | Console report | cargo exit code |
| `Verify-Project.ps1` | none | Required files, lowercase directories, task references, `.gitignore` payload rules | Console report | 0 pass, 1 fail |

## 2. Windows assumptions that were found

- `Build-NOVA.ps1` uses backslash paths (`kernel\Cargo.toml`, `tools\limine\...`)
  and looks for `xorriso.exe` at `C:\msys64\usr\bin`.
- `Check-Environment.ps1` and `Test-NOVA.ps1` look for QEMU under
  `C:\Program Files\qemu`.
- `Run-NOVA-VM.ps1` hardcodes `C:\Program Files\qemu\qemu-system-x86_64.exe`.
- `Report-Toolchains.ps1` uses `$env:USERPROFILE` and Visual Studio paths.
- All scripts are PowerShell and are invoked by `powershell.exe` in VS Code.
- CI ran on `windows-latest` only.

None of these assumptions are wrong for a Windows host. They are the reason a
second host could not use the same entry points.

## 3. Behaviour that was preserved

The shared tooling reproduces these rules exactly:

- Formatting is checked before the kernel is built.
- The kernel is built with `-p nova-kernel --target x86_64-unknown-none`.
- The ISO is staged at the same paths and generated with the same `xorriso`
  arguments, including `-V NOVA_OS` and `-e boot/limine-uefi-cd.bin`.
- The ISO must be at least 34816 bytes and carry `CD001` at offset 32769.
- The ISO must list `nova-kernel` and an El Torito record marked `UEFI`.
- The candidate is promoted only after validation, and the previous candidate
  is copied to `nova-os-uefi-previous.iso` first.
- The boot test uses every original serial marker and the PCI count check.
- The boot test uses a temporary OVMF variable store.
- `clean` never removes the whole `build` directory and never removes the
  candidate, the previous ISO, the known-good ISO or the OVMF variable store.
- `Verify-Project.ps1` and its Windows workflow step still run unchanged.

## 4. What was added

See [`../development/CROSS-PLATFORM-TOOLING.md`](../development/CROSS-PLATFORM-TOOLING.md).
Short form: one Python standard-library implementation in `scripts/core/`,
`scripts/nova` for POSIX hosts, `scripts/nova.ps1` for Windows, per-host
VS Code tasks, and a Windows, macOS and Linux CI matrix with separate boot
jobs.

## 5. Validation status

The work was prepared from the GitHub repository only, without a local
toolchain. Nothing in this change was executed on a development host.

| Check | Status |
| --- | --- |
| PowerShell scripts unchanged | By inspection of the commit diff |
| Python syntax | NOT RUN locally; CI runs `compileall` |
| Rust formatting, check, Clippy, tests | NOT RUN; existing CI jobs cover them |
| Windows QEMU boot | NOT RUN; existing workflow covers it |
| Linux QEMU boot | New job; first result must be read in the Actions tab |
| FreeBSD | NOT RUN; advisory job only |

Do not read a created file as a passed test.

## 6. Licensing findings

- The root `LICENSE` contains the complete GNU GPL version 3 text.
- Its first line is `<!-- markdownlint-disable MD029 MD038 -->`. GitHub uses
  the start of the file to detect a licence, so the repository is reported as
  "Other" instead of GPL-3.0. The legal text is not affected.
- The text also appears reflowed compared with the canonical FSF file:
  paragraph breaks and section indentation differ. The wording is intact.
- `LICENSES.md`, `licenses/CC-BY-4.0.txt` and `third-party/INVENTORY.md` are
  consistent with each other.
- The EDK II / OVMF licence text was missing in the original audit. It was
  added later at `licenses/EDK-II-BSD-2-Clause-Patent.txt`; this correction
  does not verify redistribution terms for prebuilt binaries.

No licence file was modified in this change. Removing the first line of
`LICENSE` is a one-line fix, but it needs the owner's approval and a
byte-accurate edit on the local copy, because this environment can only
replace a whole file.

## 7. Decisions that need the owner

1. Approve removing the first comment line of `LICENSE` so GitHub detects
   GPL-3.0. Recommended: yes, one line only.
2. Approve or reject replacing the rest of `LICENSE` with the canonical FSF
   text. Recommended: no, unless a local byte comparison shows real damage.
3. Keep the ten `.ps1` scripts as full implementations, or reduce them to
   wrappers after the shared tooling has a Windows history. Recommended: keep
   them for now.
4. Keep the FreeBSD CI job advisory until a native FreeBSD host confirms a
   Rust build and a QEMU boot. Recommended: keep it advisory.
5. Add the EDK II / OVMF licence text to the repository. Needs owner approval.
6. Decide whether `SUPPORT.md` and `DISCLAIMER.md` are needed. Recommended:
   not yet; the repository has no support channel and the licence already
   contains the warranty disclaimer.
7. Provide a dedicated security and conduct contact address. Until then the
   documents point to the GitHub owner.
8. Decide whether `scripts/nova` should be executable in Git. The file is
   committed as a normal text file, so the documented command is
   `sh scripts/nova`. Setting the executable bit needs a local `git update-index
   --chmod=+x scripts/nova`.

## 8. Differences between GitHub and the local copy

The local working tree may contain uncommitted changes that this audit did
not see. Re-run `sh scripts/nova verify` and the Rust checks after you merge,
and compare `git status` before you trust the tree.
