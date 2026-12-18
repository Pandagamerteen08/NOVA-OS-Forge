# NOVA OS ISO and Release-Artifact Management

**Status:** Active policy for local bootable ISO artifacts.
**Last verified:** 2026-12-17.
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
| Current candidate UEFI ISO | `build/candidate/nova-os-uefi-candidate.iso` | 10,110,976 | `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04` | Production ISO (one `NOVA OS` entry, one normal kernel, allowlisted runtime assets); clean stabilization candidate built from `606de54701898a11af4f5f0883afc753a04b5429` (`source_dirty: false`), passed all seven tests; **not promoted** |
| Previous known-good UEFI ISO | `build/known-good/nova-os-uefi-working.iso` | 18,962,432 | `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad` | Retained, unchanged |
| Previous candidate backup | `build/candidate/nova-os-uefi-previous.iso` | In manifest/hash of that build | In manifest/hash of that build | Preserved development backup of the preceding candidate; not active or promoted |
| Previous known-good backup | `build/known-good/nova-os-uefi-previous.iso` | 4,675,584 | `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676` | Preserved legacy backup; not the current known-good |
| Legacy ISO path | `build/nova-os-uefi.iso` | 4,675,584 | `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676` | Documented legacy path; not present locally; same bytes as the legacy known-good backup |

Known-good hashes above remain unchanged and were verified during the
stabilization work. The current candidate's exact size, SHA-256,
`source_commit`, `source_dirty` and runtime-asset records are in
`build/candidate/nova-os-uefi-candidate.json` and
`build/candidate/nova-os-uefi-candidate.iso.sha256`, which must match the ISO.
A working-build candidate can carry `source_dirty: true`; the final candidate is
built and validated only from a clean commit. The current clean candidate
(`606de54`, 10,110,976 bytes, SHA-256
`c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`) passed all
seven tests and records that result in
`build/candidate/nova-os-uefi-candidate.validation.json`. The historical clean candidate from `2080ca0` passed
the then-defined six-entry suite; that record remains history and does not
describe the current seven-test suite. The known-good checksum file matches
the known-good ISO. The candidate manifest and machine-readable validation
record remain local under `build/candidate/`; historical tracked evidence was
retired from `media/` under the visual-only policy and remains in Git history.
Genuine media captures and validation provenance are indexed in
`documentation/reports/EVIDENCE-INDEX.md`. Earlier candidate hashes in prior
reports belong to their recorded commits and were not promoted.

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
  top-level fields include `kind` (`production-iso`), `iso`, `sha256`, `size`,
  `source_commit`, `source_dirty`, `entries`, `runtime_assets`, `toolchain`,
  `build`, `source_revision_start` and `source_revision_end`. `entries` has
  exactly one production entry: key `normal`, label `NOVA OS`, kernel
  `nova-kernel`, features `[]`, with kernel SHA-256 and size. `runtime_assets`
  lists exactly the four allowlisted runtime files with source, size and
  SHA-256.
- `build/candidate/nova-os-uefi-candidate.validation.json` is boot-test
  evidence. It records the ISO path, `required_entries`, SHA-256, size,
  `source_commit`, `source_dirty` and the results of the seven tests (`normal`,
  `storage_probe`, `exception`, `page_fault`, `block`, `driver`, `dma`). For
  the final clean candidate, all seven must be `passed` and the hash, size,
  source commit and clean state must match the candidate ISO and manifest. The
  four diagnostic tests build temporary single-entry images outside the
  repository and leave the production ISO unchanged.
- Routine build, VM and boot-test diagnostics now use terminal output or
  per-run system-temp files that are removed after the run. `build` and
  `promote-known-good` accept an optional explicit `--report PATH`;
  `boot-test` accepts `--report-dir DIR` and prints serial/QEMU tails on
  failure. Legacy `build/reports/` logs and history are removed by default by
  `nova clean` and are not generated by routine runs.
- `build/ovmf-vars.fd` is the local OVMF variable-store copy when present. It
  is preserved and is not an ISO artifact.
- `build/candidate/iso-root/` is disposable ISO staging.
- `build/known-good/Cargo.toml`, `build/known-good/kernel/`,
  `build/known-good/boot-protocol/` and `build/known-good/nova-os-uefi-previous.iso`
  are existing untracked files inside the preserved known-good directory. The
  current build tooling does not create the Cargo files; they are legacy
  content and must not be deleted without owner approval.

### Source commit association

New builds record `source_commit` (from `git rev-parse HEAD`) and
`source_dirty` (whether `git status --porcelain` was non-empty) in both the
candidate manifest and the boot-test validation evidence. A clean checkout
records `source_dirty: false`; a build from a modified tree records `true`.
The ISO bytes do not embed the commit; the manifest and evidence are the
machine-readable association next to the artifact. An optional explicit build report can record
commands, host details and kernel hashes; routine builds write no persistent
report, and toolchain versions or build time are not recorded automatically.

`promote-known-good` recomputes the current commit, requires a clean working
tree, and requires both the manifest and the boot-test evidence to carry that
same commit with `source_dirty: false`. The earlier baseline candidate `5a7e7c95...` was built before this metadata
was added, so it has no commit fields and cannot be promoted by the hardened
check. An earlier interim candidate recorded `source_dirty: true` and was not
promotable. The current candidate records `source_commit`
`2080ca0e45302996b35405928d58b90e018296da` and `source_dirty: false` in its
manifest and boot evidence.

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

1. checks required files, the explicit runtime-asset sources and Rust
   formatting, reusing the existing `target/` output;
2. builds one normal `nova-kernel` for `x86_64-unknown-none` from
   `Cargo.lock` and the tracked toolchain configuration;
3. stages the tracked Limine files, `boot/limine/limine.conf`, the normal
   kernel and the four allowlisted runtime assets (`/assets/audio/startup/startup-chime.wav`
   and `/assets/fonts/spleen/{spleen-8x16.bdf,LICENSE,AUTHORS}`), using the
   exact staging allowlist;
4. generates one production UEFI ISO with `xorriso`;
5. validates the ISO9660 structure, UEFI El Torito record, exact file list,
   single `NOVA OS` entry, single `/boot/limine/nova-kernel` path and runtime
   assets;
6. keeps the previous candidate as `build/candidate/nova-os-uefi-previous.iso`
   and replaces the candidate only after validation; and
7. writes the checksum and `production-iso` manifest (including runtime-asset
   records) for the validated ISO, removes any stale validation record for the
   replaced candidate and preserves `build/known-good/`.

Diagnostic test images are built separately by
`core/build.py::build_diagnostic_iso()` under a temporary directory outside the
repository; they are never staged into the production ISO.

A build never writes `build/known-good/` and never removes a valid previous
candidate after a failed build.

Expected reproducibility:

- Rebuilding from the same source commit, `Cargo.lock`, `rust-toolchain.toml`,
  tracked Limine and OVMF payloads and compatible host tools must produce a
  candidate that passes the same host checks and seven-test QEMU suite.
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
   freestanding `block-test`, `exception-test`, `page-fault-test` and
   `storage-probe-test` kernel Clippy, formatting, repository structure
   verification and the custom badge check pass.
3. The seven-test QEMU suite passes on that exact candidate ISO: `normal`,
   `storage_probe`, `exception`, `page_fault`, `block`, `driver` and `dma`.
   The suite writes `build/candidate/nova-os-uefi-candidate.validation.json`
   only when every test passes.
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
current Git commit, requires all seven boot tests (`normal`, `storage_probe`,
`exception`, `page_fault`, `block`, `driver`, `dma`) to be `passed`, and
validates the ISO structure and the single `NOVA OS` production entry. The
suite itself fails and writes no evidence unless all seven tests pass.
Promotion still relies on human checks for CI status, independent review and
owner approval; the current promotion code does not verify CI state. That
remains a manual or future hardening item.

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

1. validates the candidate checksum, manifest, runtime assets, evidence and
   production ISO structure (one `NOVA OS` entry and the normal kernel);
2. copies the current known-good to `build/known-good/nova-os-uefi-previous.iso`
   if that backup does not exist or matches, or to a hash-named backup if a
   different recoverable version already occupies the fixed name;
3. stages and verifies the candidate in `build/candidate/` and replaces
   `build/known-good/nova-os-uefi-working.iso` with a verified copy;
4. writes and verifies `build/known-good/nova-os-uefi-working.iso.sha256`;
5. prints the promotion summary to the terminal (an optional explicit
   `--report PATH` can keep a copy); and
6. verifies both the new known-good and the preserved backup.

If verification fails after replacement, the command attempts to restore the
previous known-good from the verified backup and reports the failure. Do not
delete the backup or an explicit report.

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
  previous known-good, checksum files, manifest, validation record, canonical
  OVMF variable store and real boot inputs. By default it removes disposable
  staging, `core/__pycache__` and legacy generated logs/reports;
  `--include-target` also removes `target/` and `devtools/target/`.
  `--include-reports` remains a deprecated compatibility option.
- `nova promote-known-good` is the only supported command that replaces
  `build/known-good/nova-os-uefi-working.iso`. It requires the existing
  known-good, preserves a verified backup and replaces the checksum only after
  verified staging.
- Never remove, rename or overwrite `build/known-good/nova-os-uefi-working.iso`
  or its backup by hand without explicit owner approval.
- Build outputs, ISO files, checksums, manifests and validation records stay
  untracked. Do not add `build/` content to Git or weaken `/build/` in
  `.gitignore`.

## Related ISO documents

- [ISO-CONTENTS.md](ISO-CONTENTS.md) — every file inside the current
  production ISO, its purpose and provenance, plus the isolated diagnostic
  image inputs.
- [ISO-KERNEL-IMAGE-ANALYSIS.md](ISO-KERNEL-IMAGE-ANALYSIS.md) — historical
  analysis of four packaged kernel images and the rationale for compile-time
  feature isolation; the current production ISO packages one normal kernel and
  builds diagnostic images temporarily outside the repository.
- [ISO-REPRODUCIBILITY.md](ISO-REPRODUCIBILITY.md) — observed timestamp
  variance and the fixed-date experiment.

## Current state and owner decisions

- The 2026-12-17 stabilization commit
  `606de54701898a11af4f5f0883afc753a04b5429` implements the single-entry
  production ISO, seven-test sequential suite, isolated diagnostic images and
  allowlisted runtime assets. The clean candidate ISO is 10,110,976 bytes,
  SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`
  (`source_dirty: false`) and passed all seven tests; CI results for the pushed
  commit are recorded in [PROJECT-STATUS.md](../../PROJECT-STATUS.md). No
  candidate has been promoted; both known-good ISOs remain unchanged
  (`a90508b4...` and `bdb2fd46...`).
- Historical record: the clean candidate built from `2080ca0` (23,678,976
  bytes, SHA-256
  `f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`) passed
  the then-defined six-entry QEMU suite on 2026-12-16. Implementation commit
  `1e72a6b` passed GitHub Actions run `49893573628` with all six jobs
  successful; later commits have their own tracked runs. Earlier baseline
  `226c515` passed run `49840335323`.
- Promotion of the candidate requires explicit owner approval before running
  `promote-known-good`.
- Legacy/untracked files (the legacy files under `build/known-good/`, the
  legacy known-good backup and the previous candidate backup) are preserved
  under the owner-approved cleanup; `build/nova-os-uefi.iso` is a documented
  legacy path and is not present in the current local build tree.
- Source commit and dirty-state capture is implemented in `core/project.py`,
  `core/build.py` and `core/test_boot.py`; promotion enforces a clean matching
  `HEAD`. Recording toolchain versions and build time remains a future
  improvement.

[Back to top](#nova-os-iso-and-release-artifact-management)
