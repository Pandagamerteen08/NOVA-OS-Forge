# NOVA OS custom badges

This folder is the complete custom NOVA badge system. Every badge used by the
root README and subsystem documentation is a NOVA-authored SVG rendered by
[`core/badges.py`](../../core/badges.py). No GitHub badge endpoint, Shields.io
URL, external image, external font or third-party icon set is used. The badges
are a permanent part of the NOVA visual identity, not temporary placeholders.

Dynamic badges show live repository metrics, real GitHub Actions results and
the complete GitHub Languages API inventory. The data comes from the GitHub
API and is rendered into tracked SVG files by the workflow in
[`.github/workflows/badges.yml`](../../.github/workflows/badges.yml). The
language panel lists every detected language, including languages below
GitHub's 1% native display threshold. The presentation, palette, geometry,
typography and accessibility metadata are all NOVA designs.

## Layout

```text
assets/badges/
├── README.md          this design, inventory and maintenance guide
├── data.json          machine-readable repository and validation snapshot
├── static/            static project facts rendered by core/badges.py
└── generated/         GitHub-backed repository, validation and language badges
```

Both `static/` and `generated/` are rendered from the manifest in
`core/badges.py`. Do not edit the SVGs by hand. Edit the manifest or
`data.json`, then render and check. `data.json` is also rewritten by the
refresh workflow from the GitHub API.

## Design system

- **Standard badge:** 340 x 56, `viewBox="0 0 340 56"`, 10 px rounded corners.
- **Language panel:** 460 px wide and 210 px tall for the current five
  languages, with a 26 px row per language and a 24 px footer. It uses the same
  navy background, border, icon tile, font stack, palette and accessibility
  metadata as the standard badges. The height grows with the complete language
  list so no detected language is omitted.
- **Background and border:** navy `#101C3D` with a 1 px `#2A3B6B` border.
- **Icon tile:** 40 x 40 at `x=8 y=8`, category accent at 20% fill and a 2 px
  accent stroke. The 24 x 24 icon is centred with a 2 px round stroke.
- **Text block:** starts at `x=60`. The label is uppercase, 10 px bold,
  letter-spacing 1.2, muted `#A9B8E8`. The value is 16 px bold white
  `#FFFFFF`. The font stack is a system sans-serif fallback
  (`Verdana, Geneva, DejaVu Sans, Arial, sans-serif`); no web font is loaded.
- **Palette:** blue `#2F5BFF` (platform, terminal, running), gold `#F2B84B`
  (boot, storage, queued), coral `#F05A47` (security, attention), green
  `#2EA043` (passing, contributing), purple `#6E4CFF` (documentation), teal
  `#0F766E` (community, forks), red `#E05D44` (failing), grey `#6B7280`
  (cancelled, skipped, unknown, unavailable).
- **Icons:** original simple geometric shapes (star, fork, issue, licence,
  commit, tag, check, monitor, chip, power, gear, disk, folder, terminal,
  shield, book, certificate, map, heart, lock, flag and alert). No Windows,
  Linux, macOS, GitHub or other third-party logos are used.
- **Status never relies on colour alone.** Every validation badge includes a
  state word (`passing`, `failing`, `running`, `queued`, `cancelled`,
  `unavailable`, and so on). Green is used only for a completed successful
  run, or an aggregate whose tracked jobs are all successful and whose
  workflow is complete.
- **Accessibility:** every SVG has one unique `<title>` id, one unique
  `<desc>` id, `role="img"` and `aria-labelledby` that references both. Text is
  XML-escaped. SVGs contain no scripts, event handlers, `foreignObject`,
  external `href`, embedded images or CSS URLs.

## Badge inventory

All paths below are repository-relative. The same path is the image source to
use in Markdown, for example in the root README.

### Repository metrics (generated)

| Badge file | Label / value | Category | Data source | Link target |
| --- | --- | --- | --- | --- |
| `assets/badges/generated/repo-stars.svg` | STARS / repository star count | Repository | GitHub repository API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge` |
| `assets/badges/generated/repo-forks.svg` | FORKS / repository fork count | Repository | GitHub repository API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/forks` |
| `assets/badges/generated/repo-open-issues.svg` | OPEN ISSUES / open issues excluding pull requests | Repository | GitHub issues API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/issues` |
| `assets/badges/generated/repo-license.svg` | LICENSE / SPDX licence identifier or `none` | Repository | GitHub repository API | `LICENSE` |
| `assets/badges/generated/repo-last-commit.svg` | LAST COMMIT / short SHA and date of the latest non-badge commit | Repository | GitHub commits API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/commits/main` |
| `assets/badges/generated/repo-release.svg` | RELEASE / latest release tag or `unreleased` | Repository | GitHub releases API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/releases` |

### Language inventory (generated)

| Badge file | Label / value | Category | Data source | Link target |
| --- | --- | --- | --- | --- |
| `assets/badges/generated/languages.svg` | LANGUAGES / count, total bytes and every detected language with exact bytes and percentage | Repository | GitHub Languages API (`/repos/{owner}/{repo}/languages`) | `documentation/languages/README.md` |

The language panel is a NOVA-authored SVG, not a GitHub native language bar.
It includes every language returned by the API, including PowerShell, Shell
and Linker Script below 1%. Percentages use exact integer arithmetic with one
decimal place and round-half-up, matching GitHub's one-decimal display
precision while preserving the full byte inventory. A positive language that
rounds to 0.0% shows `<0.1%` so it never appears as `0.0%`; zero bytes show
`0%`; a total of zero or unavailable data shows `unavailable`. The current
display is Rust 91.4%, Python 8.3%, PowerShell 0.2%, Shell 0.1% and Linker
Script 0.1% (rounded values can sum to 100.1%); exact byte counts remain in
`data.json`. If the API request fails, the panel shows `unavailable` instead of
stale data.

### Validation (generated)

| Badge file | Label / value | Category | Data source | Link target |
| --- | --- | --- | --- | --- |
| `assets/badges/generated/validation-overall.svg` | COMPLETE VALIDATION / aggregate state of all six tracked validation jobs plus workflow completeness | Validation | GitHub Actions runs and jobs APIs on `main` | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml` |
| `assets/badges/generated/validation-workflow.svg` | WORKFLOW RESULT / GitHub workflow conclusion (`NOVA OS Validation`) | Validation | GitHub Actions runs API for `rust-check.yml` on `main` | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml` |
| `assets/badges/generated/validation-host-overall.svg` | HOST CHECKS / combined Windows, Linux and macOS state word | Validation | GitHub Actions jobs API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml` |
| `assets/badges/generated/validation-host-windows.svg` | HOST · WINDOWS / Windows host-check state word | Validation | GitHub Actions jobs API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml` |
| `assets/badges/generated/validation-host-linux.svg` | HOST · LINUX / Linux host-check state word | Validation | GitHub Actions jobs API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml` |
| `assets/badges/generated/validation-host-macos.svg` | HOST · MACOS / macOS host-check state word | Validation | GitHub Actions jobs API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml` |
| `assets/badges/generated/validation-qemu-overall.svg` | QEMU/OVMF VALIDATION / combined Windows and Linux QEMU state word | Validation | GitHub Actions jobs API | `documentation/testing/TESTING-STRATEGY.md` |
| `assets/badges/generated/validation-qemu-windows.svg` | QEMU/OVMF · WINDOWS / Windows QEMU state word | Validation | GitHub Actions jobs API | `documentation/testing/TESTING-STRATEGY.md` |
| `assets/badges/generated/validation-qemu-linux.svg` | QEMU/OVMF · LINUX / Linux QEMU state word | Validation | GitHub Actions jobs API | `documentation/testing/TESTING-STRATEGY.md` |
| `assets/badges/generated/validation-freebsd-advisory.svg` | FREEBSD · TOOLING / FreeBSD VM tooling check state word | Validation | GitHub Actions jobs API | `https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml` |

The complete validation badge aggregates all six tracked jobs and the workflow
completeness state. It is green only when every tracked job is `passing` and
the workflow completed successfully. A failed FreeBSD job therefore makes the
complete badge red/failing even if GitHub's workflow conclusion and the
separate workflow-result badge are green. The `validation-workflow.svg` badge
reports GitHub's actual workflow conclusion; host, QEMU/OVMF and FreeBSD VM
results remain separately visible.

The FreeBSD VM tooling check runs Python tooling and repository checks inside a
FreeBSD VM and is a blocking required job after the 2026-12-18 repair (run
`50200191134` passed both tooling passes before `continue-on-error` was
removed). The displayed label is `FREEBSD · TOOLING`; the internal key
`freebsd_advisory` and filename `validation-freebsd-advisory.svg` retain the
historical identifier for compatibility. The check does not prove a native
FreeBSD Rust build or QEMU boot.

### Static project facts (static)

| Badge file | Label / value | Category | Source | Link target |
| --- | --- | --- | --- | --- |
| `assets/badges/static/status-experimental.svg` | PROJECT STATUS / pre-1.0 / experimental | Status | `PROJECT-STATUS.md` | `PROJECT-STATUS.md` |
| `assets/badges/static/platform-architecture.svg` | ARCHITECTURE / x86-64 | Platform | README current target | `#current-target` |
| `assets/badges/static/boot-uefi-limine.svg` | BOOT / UEFI + Limine | Platform | README current boot method | `#current-boot-method` |
| `assets/badges/static/kernel-rust.svg` | KERNEL / Rust no_std | Platform | Language and toolchain plan | `documentation/development/LANGUAGE-AND-TOOLCHAIN-PLAN.md` |
| `assets/badges/static/storage-read-only.svg` | STORAGE / Writable ATA + FAT | Capability | Storage architecture | `documentation/storage/STORAGE-ARCHITECTURE.md` |
| `assets/badges/static/filesystem-fat.svg` | FILESYSTEM / FAT12 / FAT16 / FAT32 | Capability | FAT directories documentation | `documentation/filesystems/FAT-DIRECTORIES.md` |
| `assets/badges/static/terminal-native.svg` | TERMINAL / 10 native commands | Capability | Terminal implementation documentation | `documentation/terminal/TERMINAL-IMPLEMENTATION.md` |
| `assets/badges/static/security-boundary.svg` | SECURITY / Validated syscall boundary | Capability | Syscall entry documentation | `documentation/syscalls/SYSCALL-ENTRY.md` |
| `assets/badges/static/docs-index.svg` | DOCS / Documentation index | Documentation | Documentation index | `documentation/README.md` |
| `assets/badges/static/docs-license.svg` | DOCS LICENSE / CC BY 4.0 | Documentation | Licence summary | `LICENSES.md` |
| `assets/badges/static/roadmap.svg` | ROADMAP / Milestone plan | Community | Project roadmap | `ROADMAP.md` |
| `assets/badges/static/contributing.svg` | CONTRIBUTE / Guide available | Community | Contributing guide | `CONTRIBUTING.md` |
| `assets/badges/static/security-policy.svg` | SECURITY POLICY / Private reporting | Community | Security policy | `SECURITY.md` |
| `assets/badges/static/milestone-kernel.svg` | MILESTONE / Kernel foundation | Milestone | Kernel completion report | `documentation/reports/KERNEL-COMPLETION-REPORT.md` |
| `assets/badges/static/milestone-terminal.svg` | MILESTONE / Terminal hardening | Milestone | Terminal implementation documentation | `documentation/terminal/TERMINAL-IMPLEMENTATION.md` |

Do not create duplicate badges with slightly different names. If a new static
fact or dynamic data source is genuinely useful, add one manifest entry in
`core/badges.py`, render the badge, add it to this inventory and reference it
from the most relevant documentation only.

## Snapshot data

`data.json` is the machine-readable snapshot used for offline rendering and
checking. Its schema is version 1:

- `schema`: integer `1`.
- `repository`: `owner/name` of the GitHub repository.
- `metrics`: `stars`, `forks`, `open_issues`, `license`, `last_commit`
  (`sha`, `short`, `date`) and `release`. A `null` value means the API did not
  provide usable data and renders as the grey `unavailable` word, never as a
  number or a success.
- `languages`: complete mapping of GitHub Linguist language name to byte count
  from `/repos/{owner}/{repo}/languages`, or `null` when the API request failed.
  The panel renders all entries, including below-1% languages, and calculates
  percentages from these bytes.
- `validation`: `workflow`, `run_id`, `status`, `conclusion`, `head_sha` and
  `jobs`. `jobs` has exactly the keys `host_windows`, `host_linux`,
  `host_macos`, `qemu_windows`, `qemu_linux` and `freebsd_advisory`. Each job
  is either an object with `name`, `status` and `conclusion`, or `null` when
  that job is absent from the latest run.

The initial tracked snapshot recorded the 2026-12-16 baseline: 1 star, 0 forks,
0 open issues, GPL-3.0, last commit `226c515`, no release, and validation run
`49840335323` with all six jobs successful. That paragraph is historical;
`data.json` and the refresh workflow are the live source. As a historical
record, the 2026-12-18 closeout snapshot listed validation run `50201312949` at
`4f60b4c` with all six jobs successful, refreshed by badge workflow run
`50202126001`. The live `data.json` file holds the latest snapshot; later
commits and badge refreshes are tracked by the workflow.

### API sources and edge cases

- **Stars, forks and licence:** `/repos/{owner}/{repo}`. A missing licence or
  SPDX `NOASSERTION` is shown as `none`; a failed request renders
  `unavailable`.
- **Open issues:** paginated `/repos/{owner}/{repo}/issues?state=open`.
  Entries with a `pull_request` field are excluded so pull requests are not
  counted as issues. A failure renders `unavailable`.
- **Last commit:** `/repos/{owner}/{repo}/commits?sha=main`. Commits with a
  message starting `chore(badges):` are skipped so refreshing badges never
  makes the last-commit badge chase its own commit.
- **Release:** `/releases/latest`. HTTP 404 means `unreleased`; a prerelease
  tag is annotated `(pre-release)`; an API failure renders `unavailable`.
- **Languages:** `/repos/{owner}/{repo}/languages`. The complete response is
  stored in `data.json` and rendered into `generated/languages.svg`. A failed
  request renders the panel as `unavailable`; it never keeps stale language
  percentages. Formatting is deterministic one-decimal half-up rounding with
  `<0.1%` for positive values rounding to zero and `0%` for exact zero bytes;
  no `.gitattributes` change or separate generator is involved.
- **Validation:** the latest run of `rust-check.yml` on `main`, then all jobs
  for that run. The job badges use exact job names from the validation
  workflow. `validation-workflow.svg` uses the actual workflow status and
  conclusion from the runs API. `validation-overall.svg` (COMPLETE VALIDATION)
  combines every tracked job state with workflow completeness, so it can never
  be green while any tracked job is failing, missing, unavailable, queued or
  running, or while the workflow is incomplete. If the jobs request fails, the
  job badges and complete validation badge render `unavailable` while the
  workflow-result badge still reports the actual run state. If no run exists,
  badges show `not run`. The workflow always fetches the latest run from the
  API instead of trusting an older event payload; an older run cannot overwrite
  newer data because each refresh queries the latest API state.
- **Rate limits:** a run uses about nine to eleven authenticated API requests
  against the built-in token's 5,000-request-per-hour limit. A 403 with zero
  remaining or a 429 is retried once after a bounded `Retry-After` delay; if it
  still fails, the affected values become `unavailable` and the error is
  logged. No external service, personal access token or extra secret is
  required.

### State mapping

| GitHub state | Badge word | Accent | Meaning |
| --- | --- | --- | --- |
| `completed` + `success` | `passing` | green | Validation succeeded. |
| `completed` + `failure` | `failing` | red | Validation failed. |
| `completed` + `timed_out` | `timed out` | red | Validation timed out. |
| `completed` + `startup_failure` | `startup failure` | red | Workflow could not start. |
| `completed` + `action_required` | `action required` | red | Manual action is required. |
| `completed` + `cancelled` | `cancelled` | grey | Run was cancelled. |
| `completed` + `skipped`, `neutral` or `stale` | same word | grey | Not a success. |
| `queued`, `requested`, `waiting` or `pending` | `queued` | gold | Waiting to run. |
| `in_progress` | `running` | blue | Currently running. |
| Missing job in a completed run | `not run` | grey | No result exists. |
| API failure or unknown state | `unavailable` | grey | Data could not be verified. |

An aggregate host-check, QEMU/OVMF or complete-validation badge is green only
when every member is `passing` and the workflow is complete. Failure states
(`failure`, `timed_out`, `startup_failure`, `action_required`) win, followed by
running, queued/pending, unavailable, cancelled, skipped, missing and neutral
or stale states. A missing job is never treated as success, an API failure is
never treated as success, and a partial success or incomplete run is never
shown as green. The complete validation badge includes all six tracked jobs,
the host and QEMU aggregates and the separate FreeBSD job.

## Refresh workflow

`.github/workflows/badges.yml` refreshes the badges automatically:

- **Triggers:** daily schedule (repository metrics and languages),
  `workflow_run` for `NOVA OS Validation` with `requested`, `in_progress` and
  `completed` events (filtered to `push` runs on `main`), and manual
  `workflow_dispatch`. A push to `main` runs validation, and its `workflow_run`
  refreshes the language panel from the new tree; the daily schedule also
  refreshes it when no validation run occurs.
- **Permissions:** no top-level write access. The single refresh job gets
  `contents: write`, `actions: read` and `issues: read`; no other secrets are
  used beyond the built-in `GITHUB_TOKEN`.
- **Concurrency:** one `nova-custom-badges` group with
  `cancel-in-progress: true`, so overlapping refreshes cannot race.
- **Steps:** check out `main`, run `--update` (repository metrics, validation
  and the complete GitHub Languages API list), run `--check` and the badge
  tests, then commit only changes under `assets/badges` (including new untracked
  badge files). The commit step exits without a commit when nothing under
  `assets/badges` changed, rejects staged paths outside `assets/badges`, uses
  the message `chore(badges): refresh custom badge data [skip ci]`. Immediately
  before pushing it fetches `origin/main` and aborts with a clear failure if
  `main` advanced during the refresh, so it never rebases or force-pushes an
  older snapshot over newer data.
- **No loop:** this workflow has no `push` trigger, so its own commit cannot
  trigger it. `[skip ci]` keeps the validation workflow from running for a
  badge-only commit. Last-commit selection also skips badge commits.
- **Failure behavior:** API errors are converted to grey `unavailable` states
  instead of preserving a stale green badge. If the update cannot write files
  or a validation step fails, the workflow fails and does not commit.

## Generation, checking and maintenance

All commands use only the Python standard library.

```text
python core/badges.py --check     # offline validation; no files written
python core/badges.py --render    # render SVGs from existing data.json
python core/badges.py --update    # GitHub API refresh; needs GITHUB_TOKEN
python -m unittest discover -s core -p 'test_badges.py'
```

`--check` verifies:

- the manifest has unique slugs and filenames and every expected badge exists;
- `data.json` has valid types, all required job keys and a valid `languages`
  object or `null`;
- every SVG matches the deterministic rendering from the manifest and data;
- every SVG is valid XML with `role="img"`, `aria-labelledby`, one non-empty
  `<title>`, one non-empty `<desc>`, no forbidden elements or attributes, no
  event handlers, no external references/data URLs and no scripts;
- no unexpected or unused SVG exists under `static/` or `generated/`;
- no badge asset, `data.json` or this README contains a third-party badge
  service URL;
- every badge path in the manifest is listed in this README inventory.

To change a static fact, edit its `StaticBadge` entry in `core/badges.py` and
run `--render`, then `--check`. To add a dynamic badge, extend the manifest,
the API collection in `core/badges.py`, `data.json` when needed, this
inventory and the tests; update the refresh workflow only if the API source
needs a permission that is not already granted.

## Alt text and documentation use

SVG `<title>` and `<desc>` contain the current label and value, so assistive
technology always receives the current data. Markdown alt text is static in
the document, so use a stable, meaningful description for dynamic badges
instead of repeating a number or status that changes:

```markdown
[![NOVA OS repository stars](assets/badges/generated/repo-stars.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge)
[![NOVA OS complete validation status](assets/badges/generated/validation-overall.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)
[![NOVA OS GitHub workflow result](assets/badges/generated/validation-workflow.svg)](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml)
[![NOVA OS complete language inventory](assets/badges/generated/languages.svg)](documentation/languages/README.md)
[![NOVA OS architecture: x86-64](assets/badges/static/platform-architecture.svg)](#current-target)
```

The root README shows the complete collection. Subsystem documents should show
only the small group that is relevant to them, for example Terminal
documentation shows the Terminal, security boundary and validation badges,
while storage documentation shows storage, filesystem and validation badges.
Do not copy asset files. Reference the canonical file path from every document
that uses it.

## Validation and safety

`core/test_badges.py` covers all state mappings (success, failure, timed out,
startup failure, action required, cancelled, skipped, neutral, stale, queued,
requested, in progress, waiting, pending, missing job, missing run and API
failure), combined host/QEMU/FreeBSD/complete-validation states including the
five-success-plus-FreeBSD-failure case, rendered text and status colours,
incomplete runs, missing jobs, API failures and a newer run replacing an older
run, fixture API payload collection, complete language fetch and percentage
rendering including below-1% languages and the unavailable state,
deterministic rendering, inactive-write behavior, XML escaping of hostile
labels and values, SVG safety rejection, `--check` failure for stale, missing
or unexpected files, README inventory coverage, and the refresh workflow's
triggers, permissions, concurrency, loop guards and badge-only commit guard.
Tests never use the network.

No badge SVG embeds a raster image, external stylesheet, web font, script,
animation or link. The only URL-looking string in an SVG is the standard XML
namespace `http://www.w3.org/2000/svg`; all actual link targets live in the
Markdown wrapper.

## Licence, provenance and ISO exclusion

The badge artwork in this folder is original NOVA vector artwork drawn from
simple geometric shapes. No third-party artwork, logos or icon sets were
copied or traced. The SVGs and this documentation are Copyright (C) 2026
Pandagamerteen08 and licensed under the Creative Commons Attribution 4.0
International licence (CC BY 4.0). The exact licence text is in
[`licenses/CC-BY-4.0.txt`](../../licenses/CC-BY-4.0.txt); the project summary
is in [`LICENSES.md`](../../LICENSES.md). Branding assets remain under
[`assets/branding/`](../branding/README.md).

These files are tracked so GitHub can render badges in Markdown. They are not
OS assets and must not enter the bootable ISO. The ISO build copies only the
Limine configuration, the Limine boot files, the normal production kernel and
the explicit runtime-asset allowlist (startup WAV and Spleen BDF/licence/
attribution files), then checks the exact staging allowlist and final ISO file
list. Any file outside that allowlist fails the build. No `.gitignore` rule is involved; a future OS
asset must be added to the build allowlist on purpose, and documentation
badges stay out.

[Back to top](#nova-os-custom-badges)
