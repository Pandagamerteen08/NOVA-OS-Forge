# NOVA OS ISO and Release-Artifact Management

**Status:** Active policy for local bootable ISO artifacts.
**Last verified:** 2026-12-15.
**Scope:** Local `build/` artifacts and the known-good promotion path. ISO files
are untracked and are not committed to Git.

This policy records the actual artifact layout, verification commands, build
reproducibility limits, promotion criteria, rollback procedure and protection
rules implemented by [`core/build.py`](../../core/build.py),
[`core/project.py`](../../core/project.py), [`core/clean.py`](../../core/clean.py)
and [`core/test_boot.py`](../../core/test_boot.py). It does not promote or
delete any ISO.

## Current artifacts

`build/` is ignored by Git. The active locations are defined in
`core/project.py`.

| Role | Path | Size (bytes) | SHA-256 | State |
| --- | --- | ---: | --- | --- |
| Current candidate UEFI ISO | `build/candidate/nova-os-uefi-candidate.iso` | See manifest | See manifest and `.sha256` | Built from the clean final closeout commit; six-entry QEMU-tested; **not promoted** |
| Previous known-good UEFI ISO | `build/known-good/nova-os-uefi-working.iso` | 18,962,432 | `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad` | Retained, unchanged |
| Previous candidate backup | `build/candidate/nova-os-uefi-previous.iso` | 21,137,408 | `ac32c0855d090dbe986d2a0bef8dbb5f947b3b97cba215d66a2452820eb2c426` | Automatic backup from the `a834c4e` candidate; not promoted |
| Previous known-good backup | `build/known-good/nova-os-uefi-previous.iso` | 4,675,584 | `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676` | Preserved legacy backup; not the current known-good |
| Legacy ISO | `build/nova-os-uefi.iso` | 4,675,584 | `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676` | Same bytes as the legacy known-good backup; not active tooling output |

Known-good and backup hashes above were measured with `sha256sum` on
2026-12-15. The current candidate's exact size, SHA-256, `source_commit` and
`source_dirty` are in `build/candidate/nova-os-uefi-candidate.json` and
`build/candidate/nova-os-uefi-candidate.iso.sha256`, which match the ISO. The
known-good checksum file matches the known-good ISO. Earlier recorded candidate
hashes are `e579ee8a49656c909c547ba6f7f9f9140164e0b3d7285a0f27b4ac6bc07c38d8`
from `fa12b84` and `53651adc7cc27d389e86d5c6f9dd01fce3860401af461f940ab0f22633883f26`
from the previous dirty closeout build; both were superseded by later clean
builds and were not promoted.

ISO builds are not byte-for-byte reproducible by default. Closeout builds from
different commits produced different hashes (`8bd30acd...` from `74d425a`,
`edf0c876...` from `c123799`, `e579ee8a...` from `fa12b84`, and
`ac32c085...` from `a834c4e`). The causes,
fixed-date experiment and limits are in
[ISO-REPRODUCIBILITY.md](ISO-REPRODUCIBILITY.md). Treat each SHA-256 as a
per-build identifier and use the manifest's `source_commit` and `source_dirty`
fields for source association. The current build tool does not pin image
timestamps; fixing that is a recommended change that has not been applied.

Other local paths:

- `build/candidate/nova-os-uefi-candidate.json` is the candidate manifest. Its
  top-level fields are `kind`, `iso`, `sha256`, `size`, `source_commit`,
  `source_dirty` and `entries`. Each entry records a boot key, label, kernel
  name, feature list, kernel SHA-256 and kernel size.
- `build/reports/qemu/consolidated-validation.json` is boot-test evidence. It
  records the ISO path, required entries, SHA-256, size, `source_commit`,
  `source_dirty` and the results of the six tests (`normal`, `exception`,
  `page_fault`, `block`, `driver`, `dma`). For the current candidate, all six
  are `passed` and the hash and size match the candidate ISO.
- `build/reports/latest-build.txt` and `build/reports/history/` contain build
  logs. `build/reports/qemu/` contains per-boot logs. These reports may record
  local host paths and must not be committed.
- `build/ovmf-vars.fd` is the local OVMF variable-store copy. It is preserved
  and is not an ISO artifact.
- `build/candidate/iso-root/` is disposable ISO staging.
- `build/known-good/Cargo.toml`, `build/known-good/kernel/`,
  `build/known-good/boot-protocol/` and `build/known-good/nova-os-uefi-previous.iso`
  are existing untracked files inside the preserved known-good directory. The
  current build tooling does not create the Cargo files; they are legacy
  content and must not be deleted without owner approval.

### Source commit association

New builds record `source_commit` (from `git rev-parse HEAD`) and
`source_dirty` (whether `git status --porcelain` was non-empty) in both the
candidate manifest and the consolidated boot-test evidence. A clean checkout
records `source_dirty: false`; a build from a modified tree records `true`.
The ISO bytes do not embed the commit; the manifest and evidence are the
machine-readable association next to the artifact. The build log also records
commands, host details and kernel hashes but not toolchain versions or build
time.

`promote-known-good` recomputes the current commit, requires a clean working
tree, and requires both the manifest and the boot-test evidence to carry that
same commit with `source_dirty: false`. The earlier baseline candidate
`5a7e7c95...` was built before this metadata was added, so it has no commit
fields and cannot be promoted by the hardened check. The current candidate was
built cleanly from the final closeout commit; its exact SHA-256 is in
`build/candidate/nova-os-uefi-candidate.json` and
`build/candidate/nova-os-uefi-candidate.iso.sha256`, and it carries matching
`source_commit`/`source_dirty: false` fields in its manifest and boot evidence.

That enforces local Git correspondence only. A Git commit is not a signature
bound inside the ISO; reviewers must still confirm the commit passed the
complete CI workflow and independent review. Recording toolchain versions and
build time in metadata remains a future improvement.

## SHA-256 verification

Run these from the repository root.

Linux, Unix, macOS and Git Bash:

```sh
sha256sum build/candidate/nova-os-uefi-candidate.iso build/known-good/nova-os-uefi-working.iso
(cd build/candidate && sha256sum -c nova-os-uefi-candidate.iso.sha256)
(cd build/known-good && sha256sum -c nova-os-uefi-working.iso.sha256)
```

Windows PowerShell:

```powershell
Get-FileHash -Algorithm SHA256 build/candidate/nova-os-uefi-candidate.iso
Get-FileHash -Algorithm SHA256 build/known-good/nova-os-uefi-working.iso
Get-Content build/candidate/nova-os-uefi-candidate.iso.sha256
Get-Content build/known-good/nova-os-uefi-working.iso.sha256
```

Also compare the file size with the table above. A hash match without the
expected size, or a checksum file that names a different hash, is not enough.

## Build and reproducibility expectations

The build command is `nova build` (`sh scripts/unix/nova.sh build` on Unix-like
hosts or `.\\scripts\\windows\\nova.ps1 build` on Windows). It:

1. checks required files and Rust formatting;
2. builds four isolated kernels for `x86_64-unknown-none` from `Cargo.lock` and
   the tracked toolchain configuration;
3. stages the tracked Limine files and `boot/limine/limine.conf` with the four
   kernels, using the exact staging allowlist;
4. generates one consolidated UEFI ISO with `xorriso`;
5. validates the ISO9660 structure, UEFI El Torito record, file list and menu;
6. keeps the previous candidate as `build/candidate/nova-os-uefi-previous.iso`
   and replaces the candidate only after validation; and
7. writes the checksum and manifest for the validated ISO.

A build never writes `build/known-good/` and never removes a valid previous
candidate after a failed build.

Expected reproducibility:

- Rebuilding from the same source commit, `Cargo.lock`, `rust-toolchain.toml`,
  tracked Limine and OVMF payloads and compatible host tools must produce a
  candidate that passes the same host checks and six-entry QEMU suite.
- Byte-identical output is **not guaranteed** by the current tooling. The ISO
  generation step does not pin a source date or modification time, and the
  manifest and validation evidence record local paths. Kernel binaries and
  `xorriso` output may also vary with toolchain or host versions.
- A SHA-256 is the identity of the exact artifact tested and promoted. Do not
  claim a rebuild has the same hash unless the build has been shown to be
  reproducible on that host and toolchain.

## Promotion criteria

A candidate is ready for promotion only when all of the following are met:

1. It was built from the reviewed source tree on `main`, and that source commit
   has passed the complete `NOVA OS Validation` workflow on GitHub Actions with
   all six jobs successful.
2. Host tests, host and freestanding checks, host and freestanding Clippy,
   freestanding block-test Clippy, formatting, repository structure
   verification and the language-summary check pass.
3. The consolidated QEMU suite passes all six entries on that exact candidate
   ISO: `normal`, `exception`, `page_fault`, `block`, `driver` and `dma`. The
   suite writes `build/reports/qemu/consolidated-validation.json` only when
   every test passes.
4. The candidate checksum file, candidate manifest and boot-test evidence all
   report the same SHA-256 and size as the candidate ISO, and the manifest and
   evidence record the clean current `HEAD` as `source_commit` with
   `source_dirty: false`.
5. An independent review has examined the changes and the ISO structure, with
   no unresolved critical or high-severity findings.
6. The owner explicitly approves replacing the known-good ISO.
7. The existing known-good ISO is present and its size and SHA-256 are
   recorded before promotion, so that the backup path can preserve it.

Tooling note: `promote-known-good` checks the candidate checksum, manifest,
evidence hash and size, requires the manifest and evidence to match the clean
current Git commit, requires the four required menu entries to be `passed`,
validates the ISO structure, and records the other test results in the
promotion report. The consolidated harness itself fails the whole suite and
writes no evidence unless all six tests pass. Promotion still relies on human
checks for CI status, full six-entry evidence review, independent review and
owner approval; the current promotion code does not independently verify the
`driver` and `dma` result fields or CI state. Those remain manual or future
hardening items.

## Promotion procedure and rollback

Promotion is a separate explicit command:

```text
sh scripts/unix/nova.sh promote-known-good
```

or on Windows:

```powershell
.\scripts\windows\nova.ps1 promote-known-good
```

Before running it, confirm the criteria above and record the current
known-good hash (`a90508b4...`). The command:

1. validates the candidate checksum, manifest, evidence and ISO structure;
2. copies the current known-good to `build/known-good/nova-os-uefi-previous.iso`
   if that backup does not exist or matches, or to a hash-named backup if a
   different recoverable version already occupies the fixed name;
3. stages and verifies the candidate in `build/candidate/` and replaces
   `build/known-good/nova-os-uefi-working.iso` with a verified copy;
4. writes and verifies `build/known-good/nova-os-uefi-working.iso.sha256`;
5. writes `build/reports/known-good-promotion.txt`; and
6. verifies both the new known-good and the preserved backup.

If verification fails after replacement, the command attempts to restore the
previous known-good from the verified backup and reports the failure. Do not
delete the backup or the promotion report.

Manual rollback, if a promoted ISO later must be reverted, uses the preserved
backup. Verify the backup hash first, then copy it into place only after
confirming the backup is the intended previous version:

```sh
sha256sum build/known-good/nova-os-uefi-previous.iso
# Confirm the hash matches the recorded previous known-good, then:
cp build/known-good/nova-os-uefi-previous.iso build/known-good/nova-os-uefi-working.iso
```

On Windows, verify the backup, copy it into place and verify the restored file:

```powershell
Get-FileHash -Algorithm SHA256 build/known-good/nova-os-uefi-previous.iso
Copy-Item -LiteralPath build/known-good/nova-os-uefi-previous.iso -Destination build/known-good/nova-os-uefi-working.iso -Force
Get-FileHash -Algorithm SHA256 build/known-good/nova-os-uefi-working.iso
```

Rewrite `build/known-good/nova-os-uefi-working.iso.sha256` from the restored
file's verified hash, then verify the restored ISO with both the size and hash.
Do not promote or roll back by hand-editing the manifest or evidence files.

## Protection against overwriting the known-good ISO

- `nova build` writes only under `build/candidate/` and never writes
  `build/known-good/`.
- `nova boot-test` reads the ISO and copies the tracked OVMF variables to a
  temporary file; it never modifies the ISO, the OVMF variable store or the
  known-good directory.
- `nova clean` preserves the candidate, previous candidate, known-good,
  previous known-good, checksum files, manifest, canonical OVMF variable store
  and latest build report. It removes only disposable staging and building
  files, with optional `--include-target` and `--include-reports` flags.
- `nova promote-known-good` is the only supported command that replaces
  `build/known-good/nova-os-uefi-working.iso`. It requires the existing
  known-good, preserves a verified backup and replaces the checksum only after
  verified staging.
- Never remove, rename or overwrite `build/known-good/nova-os-uefi-working.iso`
  or its backup by hand without explicit owner approval.
- Build outputs, ISO files, checksums, manifests and reports stay untracked.
  Do not add `build/` content to Git or weaken `/build/` in `.gitignore`.

## Related ISO documents

- [ISO-CONTENTS.md](ISO-CONTENTS.md) — every file inside the current
  development ISO, its purpose and provenance.
- [ISO-KERNEL-IMAGE-ANALYSIS.md](ISO-KERNEL-IMAGE-ANALYSIS.md) — analysis of
  the four kernel images and the recommendation to keep them separate.
- [ISO-REPRODUCIBILITY.md](ISO-REPRODUCIBILITY.md) — observed timestamp
  variance and the fixed-date experiment.

## Current state and owner decisions

- The clean candidate ISO was built from the final closeout commit, passed the
  local six-entry QEMU suite, and carries matching `source_commit` and
  `source_dirty: false` metadata. Its exact size and SHA-256 are in the
  manifest and checksum. It has **not** been promoted. The known-good ISO
  remains `a90508b4...`.
- Promotion of the candidate requires explicit owner approval before running
  `promote-known-good`.
- Legacy/untracked files (`build/nova-os-uefi.iso`, the legacy files under
  `build/known-good/`, and the previous candidate backup) are preserved. Any
  cleanup requires owner approval; none was performed by this policy.
- Source commit and dirty-state capture is implemented in `core/project.py`,
  `core/build.py` and `core/test_boot.py`; promotion enforces a clean matching
  `HEAD`. Recording toolchain versions and build time remains a future
  improvement.

[Back to top](#nova-os-iso-and-release-artifact-management)
