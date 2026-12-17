# CI Repair and Language Accounting Report

> **Historical report note:** This records the 2026-12-12 CI repair at
> `865b2b0`. Paths such as `scripts/Test-NOVA.ps1`, `scripts/core/...`,
> `documentation/LANGUAGES.md`, `core/languages.py` and the `nova languages`
> command are historical and are not current guidance. The shared CLI now
> lives in `core/cli.py`; GitHub Linguist remains authoritative for language
> statistics.

Date: 2026-12-12
Baseline commit: `865b2b0`
Workflow: `.github/workflows/rust-check.yml`, 10 checks

## 1. What failed

Run `48996266479` on `865b2b0` completed 4 of 10 checks and failed 6.

| Check | Failing step | Log evidence |
| --- | --- | --- |
| Controlled exception validation (Windows) | Run controlled exception test | `[FAIL] Missing serial marker: process user task` |
| Controlled page-fault validation (Windows) | Run controlled page-fault test | `[FAIL] Missing serial marker: process user task` |
| QEMU boot validation (Windows) | Boot NOVA in QEMU | `[FAIL] Missing serial marker: process user task` |
| Host checks (Windows) | Check the language summary is current | `documentation/LANGUAGES.md is out of date.` |
| Host checks (Ubuntu) | Check the language summary is current | `documentation/LANGUAGES.md is out of date.` |
| Host checks (macOS) | Check the language summary is current | `documentation/LANGUAGES.md is out of date.` |

The Linux boot and Linux controlled-test jobs passed at the same commit. The
ISO also built in all three Windows jobs. Only the PowerShell boot harness
failed.

## 2. Root cause of the three Windows boot failures

`scripts/Test-NOVA.ps1` and `scripts/core/test_boot.py` each held their own
copy of the required serial markers.

- K4.12 to K4.14 replaced the single user-program test with a four-process
  loader test, a fault-injection test and repeated lifecycle cycles. The
  marker `[PROCESS] User task finished: D` no longer exists, and neither does
  `[PROCESS] Process test passed.`.
- `test_boot.py` was updated with the new markers. The PowerShell list was
  not, so it kept requiring two strings the kernel had stopped printing.
- The boot list in `Test-NOVA.ps1` is also the early-exit list, so a stale
  entry kept the wait loop running to the timeout and then failed the marker
  check.

That is one root cause for three checks: duplicated data with no check that
the copies agree.

## 3. Root cause of the three language-summary failures

`documentation/LANGUAGES.md` and the README language block are generated from
`git ls-files`. Both were last generated before the four new K4 source files
were tracked:

| File | State at the failing commit |
| --- | --- |
| `crates/elf/src/lib.rs` | tracked, not in the summary |
| `kernel/src/arch/x86_64/loader.rs` | tracked, not in the summary |
| `kernel/src/process.rs` | tracked, not in the summary |
| `kernel/src/user_images.rs` | tracked, not in the summary |

The generator reported a warning about untracked source files during the K4
work, but the local gate that a developer runs did not include
`nova languages --check`. Only CI ran it, so the mismatch reached `main`.

## 4. Corrections

### 4.1 One marker list for both harnesses

- New `scripts/core/boot_markers.json` holds three lists: `normal`,
  `exception` and `page_fault`. Each entry has a `text` and a
  `description`.
- `scripts/core/test_boot.py` loads it with `load_markers()`.
- `scripts/Test-NOVA.ps1` loads the same file with `ConvertFrom-Json` and
  builds the same marker objects.
- The two stale markers are gone. `[PROCESS] Kernel root active: yes` is now
  required, so the kernel-root restoration after each user process is still
  checked.
- Both harnesses now compare `[LOADER] Frames before processes:` with
  `[PROCESS] Frames after processes:`. The numbers must be equal. A leak fails
  the boot test; before this, a leak only had to avoid a text marker.

### 4.2 Verification of the marker list

`nova verify` now fails when:

- `scripts/core/boot_markers.json` is missing or is not valid JSON,
- a section is missing or empty,
- an entry has no text or no description,
- one section repeats a marker,
- `scripts/core/test_boot.py` or `scripts/Test-NOVA.ps1` does not read the
  file.

This is the guard that the duplicated list did not have.

### 4.3 The language summary cannot go stale quietly

- `scripts/check-all.sh` now runs `nova check`, `nova verify` and
  `nova languages --check`, so the local gate runs the same language check as
  CI on every host.
- `nova languages --check` now fails when any untracked file would change the
  summary. Before, it only warned, and only about language files. The first
  attempt at this repair hit the same trap again: the new report and the new
  marker manifest were untracked when the page was generated, so the page was
  correct for the working tree and wrong for the commit.
- The generated page states the two rules that matter: only languages with
  tracked source files are listed, and Markdown, README and plain-text files
  are excluded.

### 4.4 The language table

- A language is listed only when it has at least one tracked source file. The
  table no longer shows `Assembly`, `Makefile`, `C` or `C++` at zero.
- Each row now shows its share of counted source bytes.
- `CITATION.cff` and `.github/CODEOWNERS` were the only two files that fell
  into the `Other` group of the project summary. Both are configuration and
  metadata, so `.cff` and `CODEOWNERS` are now classified as build and
  configuration. The page has no `Other` group.

## 5. GitHub's language bar and the "Other" label

GitHub reported `Rust 84.1%`, `Python 8.2%`, `PowerShell 7.2%` and
`Other 0.5%` in the screenshot. The repository languages endpoint returns:

```text
Rust 813064, Python 79625, PowerShell 69753, Linker Script 2735, Shell 1805
```

There is no `Other` key and no `Markdown` or `Text` key. The two files that
sum to 0.5% are `Shell` (0.19%) and `Linker Script` (0.28%). GitHub shows a
language by name only above 1% of counted bytes and groups the rest under
`Other`. That is a display rule, not a classification error.

The classifications themselves come from `.gitattributes`:

- `*.sh`, `*.bash`, `*.zsh` and the extensionless `scripts/nova` are
  `linguist-language=Shell linguist-detectable=true`.
- `*.ld` and `*.lds` are `linguist-language=Linker-Script
  linguist-detectable=true`.
- `*.md`, `*.txt` and `*.rst` are `linguist-detectable=false`, so no Markdown
  or plain text reaches the language totals.

`nova verify` now checks both the linker-script and the shell-script attribute
lines, so removing either classification fails the build.

Limit: `Shell` and `Linker Script` cannot reach 1% of the counted bytes without
adding padding files, which this project will not do. The generated page
therefore names them, gives their share, and states that GitHub groups them
under `Other`.

## 6. Files changed

| File | Change |
| --- | --- |
| `scripts/core/boot_markers.json` | New: the only copy of the required serial markers |
| `scripts/core/test_boot.py` | Loads the manifest; adds the free-frame equality check |
| `scripts/Test-NOVA.ps1` | Loads the manifest; drops the two stale markers; adds the frame check |
| `scripts/core/verify.py` | Validates the manifest and both readers; checks the shell attribute |
| `scripts/check-all.sh` | Runs `nova languages --check` locally |
| `scripts/core/languages.py` | Lists only languages with files; adds the share column; classifies `.cff` and `CODEOWNERS` |
| `README.md` | Language section text and the regenerated block |
| `documentation/LANGUAGES.md` | Regenerated |
| `documentation/boot/BOOT-PLAN.md` | Points at the shared marker file |
| `documentation/development/CROSS-PLATFORM-TOOLING.md` | Records the manifest and the CI steps |
| `documentation/testing/TESTING-STRATEGY.md` | Records the repair, the frame check and the previous run |
| `PROJECT-STATUS.md` | Baseline commit updated |
| `CHANGELOG.md` | Entry for this repair |

## 7. Local verification

Run on Windows 11 (AMD64) with QEMU 11.1.0 and the tracked OVMF payloads:

| Check | Result |
| --- | --- |
| `nova languages --check` | Pass |
| `nova verify` | Pass, including the manifest and shell-attribute checks |
| `Test-NOVA.ps1` (normal ISO) | Pass, exit 0 |
| `Test-NOVA.ps1 -ExceptionTest` | Pass, 97 markers |
| `Test-NOVA.ps1 -PageFaultTest` | Pass, 99 markers, frames 279 before and 279 after |
| `nova boot-test` (normal ISO) | Pass, frames 279 before and 279 after |

The PowerShell harness was exercised directly. Those three runs are the same
command the Windows CI job runs.

## 8. What this does not prove

- A local pass is not a GitHub Actions pass. Read the run for the exact commit.
- Shell and Linker Script stay below GitHub's 1% display threshold.

[Back to top](#ci-repair-and-language-accounting-report)
