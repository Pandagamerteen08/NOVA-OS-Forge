# NOVA OS Repository and Engineering Standards

**Status:** Active repository standards. This document defines how the repository is organized and how work is accepted.
**Last updated:** 2026-12-19

Where this document and a script disagree, the script is the enforced rule and
this document is the description. Fix whichever is wrong; do not let them
diverge.

---

## 1. Repository layout

### Current tracked layout

| Path | Purpose | State |
| --- | --- | --- |
| `kernel/` | Kernel library and executable, linker script | Real |
| `crates/` | Reusable Rust subsystems | 35 workspace crates; implemented policy/protocol libraries and some remaining scaffolds |
| `assets/` | Branding, custom badges, fonts and real runtime assets | Branding, custom badge SVGs (`static/` and `generated/`), the Spleen font, the startup WAV and the trust metadata are real; no empty asset category placeholders remain |
| `media/` | Project screenshots, videos and conceptual diagrams (visual media only) | Genuine QEMU screenshots, conceptual diagrams and `media/README.md`; no logs, evidence files or empty placeholders |
| `services/` | Trusted ring-3 service sources | 16 service trees (`supervisor`, `storage`, `service-manager`, `runtime-log`, `settings`, `accounts`, `device-manager`, `network`, `audio`, `display`, `package`, `update`, `recovery`, `installer`, `setup`, `session`) built into the kernel image |
| `applications/` | Native end-user application sources | `terminal`, `files`, `settings`, `system-monitor`, `package-manager`, `help` and shared `pre-desktop-common.rs` |
| `tests/` | Cross-component probes and integration test sources | `probes/{storage-probe,storage-write-probe,nexe-probe,terminal-security}` and `apps/window-test` |
| `startup/` | Native startup overlay application source | Embedded in the kernel at build time |
| `userland/` | Shared ring-3 client libraries | `libs/ui/` |
| `devtools/` | Host-side format, signing, packaging and asset tools | Real Rust host tool crate |
| `boot/limine/` | Bootloader configuration | Real |
| `tools/` | Protected Limine and OVMF payloads and notes | Protected; no empty category placeholders |
| `core/` | Shared Python host tooling used by both platform folders | Real |
| `scripts/` | Thin platform launchers in `unix/` and `windows/` | Real; all Windows task scripts forward to the shared CLI |
| `documentation/` | Architecture, standards, research, plans | Real |
| `third-party/` | Third-party inventory and notices | Real; `INVENTORY.md`; no empty `licenses/` placeholder |
| `licenses/` | License texts referenced by `LICENSES.md` | Real |
| `.github/workflows/` | CI | Real |

### Repository directories

The previous empty placeholder trees and their 372 `.gitkeep` files were
removed with owner approval (including empty placeholders under protected
`tools/` and `boot/`). Do not create an empty directory in Git to "make the
tree match" or retain `.gitkeep` placeholders. Create a directory with its
first real file. Future directories appear only when real content exists:
`applications/<app>/` for end-user applications, `services/<area>/` for
services, `devtools/` for NOVA-owned development tools, `tests/` for
cross-component fixtures and `sdk/` when public SDK content exists.

### Naming rules

- **Directories:** lowercase, hyphens or no separator. `Verify-Project.ps1`
  fails on any directory below the root that contains an uppercase letter.
- **Documents:** `UPPERCASE-WITH-HYPHENS.md`.
- **Rust files:** `snake_case.rs`.
- **Scripts:** `Verb-Noun.ps1`, matching the existing set.
- **Build output:** never tracked. `build/` and `target/` are ignored.

### Asset and media rules

- `assets/` holds NOVA-owned runtime or distributable assets: branding,
  cursors, fonts, icons, sounds, themes and wallpapers.
- `media/` holds visual media only: screenshots, videos and conceptual
  diagrams. It is not a home for branding, badge artwork, logs, test output,
  JSON records or rendered log/test excerpts.
- `assets/badges/` is the canonical home for custom NOVA badge SVGs, their
  machine-readable snapshot and the badge guide. Every badge must be a custom
  NOVA design; do not use Shields.io, GitHub badge endpoints or other generic
  badge services. Generated badges are refreshed by the badge workflow and
  checked offline by the shared tooling.
- `assets/branding/` is the only canonical home for logos and wordmarks.
  `media/branding/` does not exist and must not be recreated.
- Screenshots go under `media/screenshots/<area>/` with the areas `boot`,
  `terminal`, `desktop`, `applications`, `settings` and `hardware`. Recordings
  go under `media/videos/<area>/` with the areas `boot`, `terminal`, `desktop`,
  `demonstrations` and `development`.
- No loose screenshots or videos go directly in `media/`.
- Conceptual diagrams go under `media/diagrams/<subsystem>/` with subsystem
  categories `architecture`, `boot`, `kernel`, `memory`, `processes`,
  `storage`, `graphics` and `networking`. Label conceptual diagrams as
  conceptual and record provenance and licence.
- Do not store logs, test output, diagnostic text, JSON validation records or
  rendered log/test excerpts under `media/`. Routine diagnostics use terminal
  output or temporary system files; the machine-readable validation record is
  `build/testing/nova-os-uefi-candidate.validation.json`, and historical
  tracked evidence remains in Git history.
- Do not duplicate an image. Keep one canonical copy and link it. Genuine QEMU
  screenshots must be labeled QEMU/OVMF evidence, never physical-hardware
  evidence. Provenance and licensing are recorded in `media/README.md` and
  `documentation/reports/EVIDENCE-INDEX.md`.
- Asset and media file names use lowercase kebab-case with no spaces or
  version suffixes.
- A binary asset is tracked only when something uses it or a documented plan
  names its purpose. Do not add a build pipeline before the consumer exists.
- Empty category directories are not tracked. Do not add `.gitkeep`
  placeholders; create a category directory with its first real file.

### Documentation roots

`documentation/` is the only documentation root. Do not create a second root
such as `docs/`.

---

## 2. Documentation rules

1. **One canonical document per topic.** If a second document covers the same
   topic, reduce it to a short pointer that names the canonical file.
2. **Label claims.** Every statement about capability is one of: implemented,
   tested, runtime-verified, planned, deferred. Do not let "planned" read as
   "works".
3. **No invented finality.** Application names, product branding, file
   extensions and formats are marked as working names or proposals until the
   owner settles them.
4. **No silent deletion.** When content is superseded, move the useful part to
   the canonical document and leave a pointer. Git already keeps the old text;
   a short history note is still useful to a reader.
5. **Links must resolve.** Relative links are checked before a documentation
   commit.
6. **Keep the personal guide out.** Owner-facing personal notes stay outside
   the repository unless the owner asks for them to be committed.
7. **Documentation is not a feature.** A folder, a header file or a design
   document does not make a subsystem exist.

---

## 3. Protected paths

These paths are protected. Do not edit, move, rename, regenerate, replace or
delete them without an explicit owner exception recorded in the commit
message:

- `tools/` in full, including `tools/README.md`, `tools/limine/`,
  `tools/ovmf/`.
- `tools/limine/limine.c` is the protected C source. It may be read and
  described. It must not be reformatted.
- `licenses/` and `LICENSE`: legal text is preserved exactly.
- `build/production/`, `build/testing/`, `build/known good ISO/`,
  `build/tests/` and `build/ovmf-vars.fd` are local, untracked and preserved.
  A failed build must never remove them. The testing collection holds current
  and previous testing ISO/manifest/checksum/validation files; the known-good
  collection preserves both known-good ISOs with manifests and checksums;
  `build/production/` is reserved for an owner-approved public release.
- `Cargo.lock`: change only when a dependency change is intended.

If a protected file contains a factual error, record the error in the audit or
in a nearby unprotected document. Do not fix it in place without approval.

---

## 4. Git workflow

### Branches

- `main` is the integration branch. It must build and pass CI.
- Work directly on `main` by default (D-111). Commit and push completed,
  validated work directly to `main`.
- Never create another branch (milestone, feature, fix or temporary) without
  asking the owner first and receiving explicit approval. The default answer
  is no. Do not use a branch or pull request as an automatic workflow step.
- If a task genuinely cannot be completed safely on `main`, stop and ask the
  owner before creating a branch.
- A branch that performs a broad reorganization still needs its own approval
  and move-map review before the first commit.

### Commits

- One coherent change per commit. Split by area when a change touches
  independent subsystems.
- Use conventional-commit prefixes: `feat:`, `fix:`, `docs:`, `refactor:`,
  `test:`, `build:`, `chore:`.
- The subject line says what changed. The body says why.
- Stage only the files of the change. Never stage unrelated work.
- Never use `git reset --hard`, `git clean`, force push or history rewrite.
- Never commit build output, secrets, temporary files or editor state.

### Push and review

- Commit and push completed, validated work directly to `main` after the
  owner approves the change.
- If `origin/main` advances, fetch and replay local work on top of it without
  force-push.
- After a push, confirm the remote SHA and the CI result for that commit before
  calling the work done. Pull requests are optional and never required.
- Do not commit a major change to `main` without the owner's approval.

---

## 5. Required checks

Run the smallest set that covers the change. For any change to Rust code or
workspace configuration, the full set is:

```bash
cargo fmt --all -- --check
cargo test --workspace --exclude nova-kernel
cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings
cargo check --workspace --target x86_64-unknown-none
cargo clippy --workspace --target x86_64-unknown-none -- -D warnings
cargo clippy -p nova-kernel --features block-test --target x86_64-unknown-none -- -D warnings
cargo clippy -p nova-kernel --features exception-test --target x86_64-unknown-none -- -D warnings
cargo clippy -p nova-kernel --features page-fault-test --target x86_64-unknown-none -- -D warnings
python core/cli.py verify
python core/cli.py links
python -m unittest discover -s core -p 'test_*.py'
```

Run `cargo check --workspace --exclude nova-kernel` when host compile coverage
is needed. For boot-affecting, kernel-runtime, harness or ISO-build changes,
also run `python core/cli.py build` and `python core/cli.py boot-test --all`.

For documentation-only changes:

```bash
git diff --check
python core/cli.py verify
python core/cli.py links
npx --yes markdownlint-cli2@0.24.2
```

A graphical change also needs a graphical check. A serial log proves the kernel
ran; it does not prove the screen is correct.

### Reporting results

Report each check as **PASS**, **FAIL** or **NOT RUN**. Never report NOT RUN as
PASS. Distinguish "implemented", "tested" and "runtime-verified".

---

## 6. Code standards

### General

- `no_std` where the target has no hosted environment.
- No panics in library code for input-driven conditions. Return an error.
- Checked arithmetic for any size, offset or index derived from external
  input. `checked_mul` and `checked_add`, not `+` and `*`.
- Every `unsafe` block has a comment that states the invariant it relies on.
- Keep `unsafe` blocks small and give them narrow interfaces.
- Do not duplicate logic between the kernel and a crate. If the kernel needs
  it, it belongs in the crate.
- No new dependency without a reason, a licence check and an owner decision
  for anything non-trivial.
- Public API has documentation comments. Behaviour that a caller could get
  wrong is stated, not implied.

### Geometry and buffers

- Validate every buffer before writing: address, alignment, dimensions, bytes
  per pixel, format, masks, pitch, minimum row size, total size.
- Clip with signed arithmetic so a negative coordinate cannot wrap.
- Treat a size or offset overflow as a rejected input, not as a wrapped value.

### Subsystem boundaries

- Architecture-specific code stays in the architecture area.
- Portable policy stays out of the HAL.
- A crate does not reach into kernel internals.
- Drivers do not contain global policy.

---

## 7. Third-party code and assets

Before adding any third-party file:

1. Record the exact origin, version and URL.
2. Record the license and the file that proves it.
3. Record redistribution duties, not just the license name.
4. Add it to [`../../third-party/INVENTORY.md`](../../third-party/INVENTORY.md).
5. Keep any required notice text in the repository.
6. Never copy code, firmware or binaries "to try it" into a tracked path.

Attribution alone does not satisfy every licence. GPL, BSD-style and firmware
licences each impose different duties.

Do not change a license, a copyright line, a trademark statement or SPDX
metadata without owner approval.

---

## 8. Build and output policy

- A failed build never removes or replaces the previous testing ISO.
- `build/testing/nova-os-uefi-candidate.iso` is only replaced after the new
  image passes ISO9660 and El Torito validation, with the old current ISO and
  its metadata preserved as the previous testing files.
- `build/production/` and `build/known good ISO/` are never written by an
  ordinary build or boot test. Promotion is a separate owner-approved command
  that preserves the previous known-good ISO, checksum and manifest first.
- `build/ovmf-vars.fd` and `tools/ovmf/x64/vars.fd` are never modified by a
  test; every run uses a temporary copy.
- The build writes a SHA-256 next to the candidate.
- Routine local diagnostics use terminal output or temporary system files
  cleaned after the run; no persistent logs are created in `build/` or
  `media/`. `build` and `promote-known-good` accept an optional
  `--report PATH`; `boot-test` accepts `--report-dir DIR`; `vm` accepts
  `--serial-log PATH`; `capture_evidence.py` accepts an explicit
  `--serial-log PATH`.
- The machine-readable validation record is
  `build/testing/nova-os-uefi-candidate.validation.json`.
- `Clean.ps1` forwards to shared `nova clean`: it removes disposable staging
  and legacy logs/reports by default while preserving candidates, known-good
  images, checksums, manifests, validation records, previous backups, OVMF
  variables and real boot inputs.

---

## 9. Continuous integration

### Current workflow

`.github/workflows/rust-check.yml` runs on every push to `main`, every pull
request and manual dispatch. It has these jobs:

- Host checks on Windows, Ubuntu and macOS: Python tooling compile and help,
  host workspace check, freestanding x86-64 check, formatting, workspace tests
  excluding the kernel, structure verification, link checks, shared-tooling
  tests, host Clippy and freestanding Clippy with `-D warnings`. Ubuntu also
  runs the offline custom badge check and Markdown lint.
- Consolidated QEMU boot validation on Windows and Linux: build the
  single-entry production-format testing ISO and run all seven sequential
  boot tests through `boot-test --all`. These jobs upload the testing
  manifest, checksum and validation JSON; routine logs rely on GitHub Actions
  step output.
- A blocking FreeBSD VM tooling check inside `vmactions/freebsd-vm@v1`: it
  configures the Git safe directory, verifies the checked-out commit and runs
  Python compile, CLI help, link and verification checks twice. It is not a
  native FreeBSD Rust build or QEMU boot.

The Windows job pins QEMU 11.1.0. The harness uses `-monitor stdio`, waits for
the target Limine label and verifies the loaded kernel path. A default-boot
fallback is not accepted as menu selection.

A separate `NOVA Custom Badges` workflow refreshes the custom NOVA SVG badges
from the GitHub API on a schedule and on validation runs, commits only changed
files to `main` with `[skip ci]`, and uses the built-in token without extra
secrets. Its commit pattern avoids validation loops.

### Known gaps

- No physical-hardware runner.
- No dependency, licence or vulnerability audit.
- No sanitizer or fuzz job.
- The FreeBSD check covers VM Python tooling and repository checks only; it
  does not cover a native FreeBSD Rust build or QEMU boot.

These are recorded gaps. Closing them is a separate, owner-approved change to
the workflow.

---

## 10. Definition of done

A change is done when:

1. The code or document is written, and no unrelated file is touched.
2. Formatting is clean.
3. The relevant checks pass, and the exact commands and results are reported.
4. Behaviour that cannot be checked automatically is stated as not checked.
5. Documentation is updated where behaviour, paths or expectations changed.
6. Protected paths are unchanged, or an approved exception is named.
7. If a commit was authorised, it is coherent and its message explains why.

---

## 11. Decision records

Significant decisions go in
[`NOVA-OS-PROJECT-DECISIONS.md`](NOVA-OS-PROJECT-DECISIONS.md) with:

- A stable identifier.
- The decision in one sentence.
- The reason.
- Status: accepted, provisional or superseded.
- Date.

A decision that is later reversed is not deleted. It gets status `superseded`
and a pointer to the decision that replaced it.

[Back to top](#nova-os-repository-and-engineering-standards)
