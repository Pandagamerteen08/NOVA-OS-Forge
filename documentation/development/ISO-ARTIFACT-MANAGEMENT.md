# NOVA OS ISO and Release-Artifact Management

**Status:** Active policy for local bootable ISO artifacts.
**Last verified:** 2026-12-27 (artifact layout and protection rules unchanged; current candidate/evidence are in [PROJECT-STATUS.md](../../PROJECT-STATUS.md)).
**Scope:** Local `build/` artifacts, the testing-to-known-good promotion path
and the separated production/testing/known-good layout. ISO files are untracked
and are not committed to Git.

This policy records the actual artifact layout, verification commands, build
reproducibility limits, promotion criteria, rollback procedure and protection
rules implemented by [`core/build.py`](../../core/build.py),
[`core/project.py`](../../core/project.py), [`core/clean.py`](../../core/clean.py)
and [`core/test_boot.py`](../../core/test_boot.py). It does not promote or
delete any ISO.

## Artifact layout

`build/` is ignored by Git. Three sibling directories sit directly under
`build/`; the exact directory name `known good ISO` is intentional and contains
a space:

```text
build/
├── production/
├── testing/
└── known good ISO/
```

`core/project.py` defines the active locations; build, test, clean and
promotion tooling all use these paths.

| Collection | Purpose | Current and previous versions |
| --- | --- | --- |
| `build/production/` | Stable ISO intended for eventual public download. | Reserved for an owner-approved production release. **No production release has been approved yet**, so this directory contains no ISO or invented manifest. A testing candidate is not automatically a production release. |
| `build/testing/` | Development and validation ISO collection. | Current testing candidate `nova-os-uefi-candidate.iso` plus its `.json`, `.iso.sha256` and `.validation.json`; previous testing ISO `nova-os-uefi-previous.iso` plus its `.json`, `.iso.sha256` and `.validation.json` when available. A build rotates current to previous before replacing current. |
| `build/known good ISO/` | Preserved known-good ISOs for rollback. | Current `nova-os-uefi-working.iso` plus `nova-os-uefi-working.json` and `nova-os-uefi-working.iso.sha256`; previous `nova-os-uefi-previous.iso` plus `nova-os-uefi-previous.json` and `nova-os-uefi-previous.iso.sha256`. |

The testing collection may hold a production-format, single-entry image while
it is under validation; that does not promote it into `build/production/` or
`build/known good ISO/`. Diagnostic kernels never enter the current testing
image or any future production image: the test harness builds them in temporary
single-entry images outside the repository and removes them after each test.

### Current artifacts

| Role | Path | Size (bytes) | SHA-256 | State |
| --- | --- | ---: | --- | --- |
| Current testing UEFI ISO | `build/testing/nova-os-uefi-candidate.iso` | 10,110,976 at migration | `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04` at migration | Production-format ISO (one `NOVA OS` entry, one normal kernel, allowlisted runtime assets); clean stabilization candidate built from `606de54701898a11af4f5f0883afc753a04b5429` (`source_dirty: false`), passed all seven tests; retained as a **testing artifact, not promoted** and not a released production ISO. Later clean rebuilds update the manifest, checksum and validation record together. |
| Previous testing UEFI ISO | `build/testing/nova-os-uefi-previous.iso` | Recorded in its manifest/checksum | Recorded in its manifest/checksum | Preserved backup of the preceding testing candidate; not active or promoted. The build rotates the replaced current ISO and its metadata here. |
| Current known-good UEFI ISO | `build/known good ISO/nova-os-uefi-working.iso` | 18,962,432 | `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad` | Preserved, unchanged; owner approval is required to replace it |
| Previous known-good backup | `build/known good ISO/nova-os-uefi-previous.iso` | 4,675,584 | `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676` | Preserved legacy backup; not the current known-good |
| Legacy ISO path | `build/nova-os-uefi.iso` | 4,675,584 | `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676` | Documented legacy path; not present locally; same bytes as the legacy known-good backup |

The migration to this layout preserved both known-good ISOs byte-for-byte and
recorded their original paths, sizes and SHA-256 values in manifests next to
the preserved files. The legacy untracked files `Cargo.toml`, `kernel/` and
`boot-protocol/` moved with the known-good directory and remain preserved as
legacy content; they are not created by the build tooling. Do not delete them
without explicit owner approval.

The current testing candidate's exact size, SHA-256, `source_commit`,
`source_dirty`, build metadata, toolchain versions, kernel entry and
runtime-asset records are in `build/testing/nova-os-uefi-candidate.json` and
`build/testing/nova-os-uefi-candidate.iso.sha256`, which must match the ISO.
A working-build testing candidate can carry `source_dirty: true`; a final
candidate is built and validated only from a clean commit. The eight-test
result is written to `build/testing/nova-os-uefi-candidate.validation.json`.
When the current testing ISO is replaced, its old checksum, manifest and
validation record are retained as the previous testing files; the new current
starts without stale validation evidence until `boot-test --all` passes.

ISO builds are not byte-for-byte reproducible by default. Closeout builds from
different commits produced different hashes (`8bd30acd...` from `74d425a`,
`edf0c876...` from `c123799`, `e579ee8a...` from `fa12b84`, and
`ac32c085...` from `a834c4e`). The causes, fixed-date experiment and limits
are in [ISO-REPRODUCIBILITY.md](ISO-REPRODUCIBILITY.md). Treat each SHA-256 as
a per-build identifier and use the manifest's `source_commit` and
`source_dirty` fields for source association. The current build tool does not
pin image timestamps; fixing that is a recommended change that has not been
applied.

Other local paths:

- `build/testing/nova-os-uefi-candidate.json` is the current testing manifest.
  Its top-level fields include `kind` (`production-iso`), `iso`, `sha256`,
  `size`, `source_commit`, `source_dirty`, `entries`, `runtime_assets`,
  `toolchain`, `build`, `source_revision_start` and `source_revision_end`.
  `entries` has exactly one production entry: key `normal`, label `NOVA OS`,
  kernel `nova-kernel`, features `[]`, with kernel SHA-256 and size.
  `runtime_assets` lists exactly the four allowlisted runtime files with
  source, size and SHA-256.
- `build/testing/nova-os-uefi-candidate.validation.json` is boot-test evidence.
  It records the ISO path, `required_entries`, SHA-256, size, `source_commit`,
  `source_dirty` and the results of the eight tests (`normal`, `storage_probe`,
  `storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`). For a
  validated candidate, all eight must be `passed` and the hash, size, source
  commit and clean state must match the ISO and manifest. The five diagnostic
  tests build
  temporary single-entry images outside the repository and leave the testing
  ISO unchanged.
- `build/testing/nova-os-uefi-previous.json`,
  `build/testing/nova-os-uefi-previous.iso.sha256` and
  `build/testing/nova-os-uefi-previous.validation.json` are rotated copies of
  the preceding current testing evidence, adjusted to name the previous ISO.
  If no previous evidence existed, the manifest records that provenance is
  unavailable rather than inventing a commit or result.
- `build/known good ISO/nova-os-uefi-working.json` and
  `build/known good ISO/nova-os-uefi-previous.json` record the known-good
  artifact identity, role, original path, size, SHA-256 and preservation
  provenance. The promotion command updates these manifests with the new
  artifact's source provenance and keeps the previous manifest alongside the
  preserved backup ISO, checksum and manifest. They do not claim a model,
  toolchain or source commit that was not recorded by the original build.
- Routine build, VM and boot-test diagnostics use terminal output or per-run
  external temporary files removed after the run. `build` and
  `promote-known-good` accept an optional explicit `--report PATH`; `boot-test`
  accepts `--report-dir DIR` and prints serial/QEMU tails on failure. Legacy
  `build/reports/` logs and history are removed by default by `nova clean` and
  are not generated by routine runs.
- `build/ovmf-vars.fd` is the local OVMF variable-store copy when present. It
  is preserved and is not an ISO artifact.
- `build/testing/iso-root/` is disposable ISO staging.

### Source commit association

New builds record `source_commit` (from `git rev-parse HEAD`) and
`source_dirty` (whether `git status --porcelain` was non-empty) in both the
testing manifest and the boot-test validation evidence. A clean checkout
records `source_dirty: false`; a build from a modified tree records `true`.
The ISO bytes do not embed the commit; the manifest and evidence are the
machine-readable association next to the artifact.

`promote-known-good` recomputes the current commit, requires a clean working
tree, and requires both the manifest and the boot-test evidence to carry that
same commit with `source_dirty: false`. Historical pre-metadata candidates
have no commit fields and cannot be promoted by the hardened check.

That enforces local Git correspondence only. A Git commit is not a signature
bound inside the ISO; reviewers must still confirm the commit passed the
complete CI workflow and independent review. Toolchain versions and build
time are now recorded in the build manifest; host and toolchain values still
belong to the build host and are not reproducible byte claims.

## SHA-256 verification

Run these from the repository root. Quote paths containing spaces.

Linux, Unix, macOS and Git Bash:

```sh
sha256sum build/testing/nova-os-uefi-candidate.iso \
  "build/known good ISO/nova-os-uefi-working.iso" \
  "build/known good ISO/nova-os-uefi-previous.iso"
(cd build/testing && sha256sum -c nova-os-uefi-candidate.iso.sha256)
(cd "build/known good ISO" && sha256sum -c nova-os-uefi-working.iso.sha256)
(cd "build/known good ISO" && sha256sum -c nova-os-uefi-previous.iso.sha256)
```

Windows PowerShell:

```powershell
Get-FileHash -Algorithm SHA256 build/testing/nova-os-uefi-candidate.iso
Get-FileHash -Algorithm SHA256 "build/known good ISO/nova-os-uefi-working.iso"
Get-FileHash -Algorithm SHA256 "build/known good ISO/nova-os-uefi-previous.iso"
Get-Content build/testing/nova-os-uefi-candidate.iso.sha256
Get-Content "build/known good ISO/nova-os-uefi-working.iso.sha256"
Get-Content "build/known good ISO/nova-os-uefi-previous.iso.sha256"
```

Also compare the file size with the manifest and table above. A hash match
without the expected size, or a checksum file that names a different hash, is
not enough.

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
   exact staging allowlist under `build/testing/iso-root/`;
4. generates one production-format UEFI ISO with `xorriso` and validates the
   ISO9660 structure, UEFI El Torito record, exact file list, single
   `NOVA OS` entry, single `/boot/limine/nova-kernel` path and runtime
   assets;
5. keeps the previous testing ISO and its checksum, manifest and validation
   record as the previous testing files in `build/testing/`, then replaces
   the current testing ISO only after validation;
6. writes the checksum and `production-iso` manifest (including build,
   toolchain and runtime-asset records) for the validated ISO, removes any
   stale current validation record, and preserves `build/production/` and
   `build/known good ISO/`; and
7. ensures the three sibling collection directories exist under `build/`.

Diagnostic test images are built separately by
`core/build.py::build_diagnostic_iso()` under a temporary directory outside the
repository; they are never staged into the testing or production-format ISO.

A build never writes `build/production/` or `build/known good ISO/` and never
removes a valid previous testing ISO after a failed build.

Expected reproducibility:

- Rebuilding from the same source commit, `Cargo.lock`, `rust-toolchain.toml`,
  tracked Limine and OVMF payloads and compatible host tools must produce a
  candidate that passes the same host checks and eight-test QEMU suite.
- Byte-identical output is **not guaranteed** by the current tooling. The ISO
  generation step does not pin a source date or modification time, and the
  manifest and validation evidence record local paths. Kernel binaries and
  `xorriso` output may also vary with toolchain or host versions.
- A SHA-256 is the identity of the exact artifact tested and promoted. Do not
  claim a rebuild has the same hash unless the build has been shown to be
  reproducible on that host and toolchain.

## Promotion criteria

A testing candidate is ready for promotion to known-good only when all of the
following are met:

1. It was built from the reviewed source tree on `main`, and that source commit
   has passed the complete `NOVA OS Validation` workflow on GitHub Actions with
   all six jobs successful, including the blocking FreeBSD VM tooling check.
2. Host tests, host and freestanding checks, host and freestanding Clippy,
   freestanding `block-test`, `exception-test`, `page-fault-test`,
   `storage-probe-test` and `storage-write-test` kernel Clippy, formatting, repository structure
   verification and the custom badge check pass.
3. The eight-test QEMU suite passes on that exact testing ISO: `normal`,
   `storage_probe`, `storage_write`, `exception`, `page_fault`, `block`,
   `driver` and `dma`.
   The suite writes `build/testing/nova-os-uefi-candidate.validation.json`
   only when every test passes.
4. The testing checksum file, manifest and boot-test evidence all report the
   same SHA-256 and size as the testing ISO, and the manifest and evidence
   record the clean current `HEAD` as `source_commit` with
   `source_dirty: false`.
5. An independent review has examined the changes and the ISO structure, with
   no unresolved critical or high-severity findings.
6. The owner explicitly approves replacing the known-good ISO and, separately,
   any public production release under `build/production/`.
7. The existing known-good ISO is present and its size and SHA-256 are
   recorded before promotion, so that the backup path can preserve it.

Tooling note: `promote-known-good` checks the testing checksum, manifest,
evidence hash and size, requires the manifest and evidence to match the clean
current Git commit, requires all eight boot tests (`normal`, `storage_probe`,
`storage_write`, `exception`, `page_fault`, `block`, `driver`, `dma`) to be
`passed`, and
validates the ISO structure and the single `NOVA OS` production entry. The
suite itself fails and writes no evidence unless all eight tests pass.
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
.\\scripts\\windows\\nova.ps1 promote-known-good
```

Before running it, confirm the criteria above and record the current
known-good hash (`a90508b4...`). The command:

1. validates the testing checksum, manifest, runtime assets, evidence and ISO
   structure (one `NOVA OS` entry and the normal kernel);
2. preserves the current known-good ISO and its checksum and manifest as the
   previous known-good files in `build/known good ISO/` (using a hash-named
   backup if a different recoverable version already occupies the fixed name);
3. stages and verifies the candidate under `build/testing/` and replaces
   `build/known good ISO/nova-os-uefi-working.iso` with a verified copy;
4. writes and verifies the current known-good checksum and JSON manifest, and
   preserves the previous ISO, checksum and manifest;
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
sha256sum "build/known good ISO/nova-os-uefi-previous.iso"
# Confirm the hash matches the recorded previous known-good, then:
cp "build/known good ISO/nova-os-uefi-previous.iso" "build/known good ISO/nova-os-uefi-working.iso"
```

On Windows, verify the backup, copy it into place and verify the restored file:

```powershell
Get-FileHash -Algorithm SHA256 "build/known good ISO/nova-os-uefi-previous.iso"
Copy-Item -LiteralPath "build/known good ISO/nova-os-uefi-previous.iso" -Destination "build/known good ISO/nova-os-uefi-working.iso" -Force
Get-FileHash -Algorithm SHA256 "build/known good ISO/nova-os-uefi-working.iso"
```

Rewrite `"build/known good ISO/nova-os-uefi-working.iso.sha256"` and its JSON
manifest from the restored file's verified hash and size, then verify the
restored ISO with both size and hash. Do not promote or roll back by
hand-editing the manifest or evidence files.

## Protection against overwriting the known-good ISO

- `nova build` writes only under `build/testing/` (plus creating the empty
  collection directories) and never writes `build/production/` or
  `build/known good ISO/`.
- `nova boot-test` reads the ISO and copies the tracked OVMF variables to a
  temporary file; it never modifies the ISO, the OVMF variable store or the
  known-good directory.
- `nova clean` preserves the testing current and previous ISO, manifests,
  checksums and validation records, the known-good ISOs, manifests and
  checksums, the canonical OVMF variable store and real boot inputs. By default
  it removes disposable staging, `core/__pycache__` and legacy generated
  logs/reports; `--include-target` also removes `target/` and
  `devtools/target/`. `--include-reports` remains a deprecated compatibility
  option.
- `nova promote-known-good` is the only supported command that replaces
  `build/known good ISO/nova-os-uefi-working.iso`. It requires the existing
  known-good, preserves a verified backup with checksum and manifest, and
  replaces the current metadata only after verified staging.
- Never remove, rename or overwrite `build/known good ISO/nova-os-uefi-working.iso`
  or its backup by hand without explicit owner approval.
- Build outputs, ISO files, checksums, manifests and validation records stay
  untracked. Do not add `build/` content to Git or weaken `/build/` in
  `.gitignore`.

## Related ISO documents

- [ISO-CONTENTS.md](ISO-CONTENTS.md) — every file inside the current
  production-format ISO, its purpose and provenance, plus the isolated
  diagnostic image inputs.
- [ISO-KERNEL-IMAGE-ANALYSIS.md](ISO-KERNEL-IMAGE-ANALYSIS.md) — historical
  analysis of four packaged kernel images and the rationale for compile-time
  feature isolation; the current production-format ISO packages one normal
  kernel and builds diagnostic images temporarily outside the repository.
- [ISO-REPRODUCIBILITY.md](ISO-REPRODUCIBILITY.md) — observed timestamp
  variance and the fixed-date experiment.

## Current state and owner decisions

- On 2026-12-18 the local ISO artifacts were migrated to the three sibling
  directories `build/production/`, `build/testing/` and
  `build/known good ISO/`. The migration preserved every ISO byte-for-byte and
  verified each hash, recorded original paths and hashes in manifests, and did
  not promote or reclassify any ISO. The testing candidate is retained as a
  testing artifact; `build/production/` has no approved release.
- The 2026-12-17 stabilization commit
  `606de54701898a11af4f5f0883afc753a04b5429` implements the single-entry
  production-format ISO, seven-test sequential suite, isolated diagnostic images
  and allowlisted runtime assets. Its clean candidate ISO was 10,110,976 bytes,
  SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`
  (`source_dirty: false`) and passed all seven tests. No candidate has been
  promoted; both known-good ISOs remain unchanged (`a90508b4...` and
  `bdb2fd46...`).
- Historical record: the clean candidate built from `2080ca0` (23,678,976
  bytes, SHA-256
  `f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`) passed
  the then-defined six-entry QEMU suite on 2026-12-16. Implementation commit
  `1e72a6b` passed GitHub Actions run `49893573628` with all six jobs
  successful; later commits have their own tracked runs. Earlier baseline
  `226c515` passed run `49840335323`.
- Promotion of a testing candidate into known-good, or classification of any
  artifact as a public production release under `build/production/`, requires
  explicit owner approval before running the promotion path or publishing.
- Legacy/untracked files (the legacy files under `build/known good ISO/`, the
  legacy known-good backup and the previous testing backup) are preserved under
  the owner-approved cleanup; `build/nova-os-uefi.iso` is a documented legacy
  path and is not present in the current local build tree.
- Source commit and dirty-state capture is implemented in `core/project.py`,
  `core/build.py` and `core/test_boot.py`; promotion enforces a clean matching
  `HEAD`. Build metadata now includes toolchain versions and build time; the
  previous testing and known-good manifests record whatever provenance is
  actually available and never invent missing values.

[Back to top](#nova-os-iso-and-release-artifact-management)
