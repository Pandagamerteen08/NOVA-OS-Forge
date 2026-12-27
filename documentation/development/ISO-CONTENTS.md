# NOVA OS ISO Contents

**Status:** Current production-ISO inventory.
**Last verified:** 2026-12-19 (signed `.nexe`/`.npkg` layout; no runtime log files are present in the ISO).
**Scope:** The files inside `build/testing/nova-os-uefi-candidate.iso`, as
produced by `core/build.py` and inspected with `xorriso` and the staging tree.
The testing collection retains the current validated candidate and its previous
backup; `build/production/` is reserved for an owner-approved public production
release and currently has no ISO, and the known-good ISOs are preserved under
`build/known good ISO/`.

This document is an inventory, not a promotion policy. Artifact paths, hashes,
promotion and rollback are in
[ISO-ARTIFACT-MANAGEMENT.md](ISO-ARTIFACT-MANAGEMENT.md). The production ISO
does not contain documentation, branding, badges, repository README files,
test probes or diagnostic kernels.

## Current production ISO tree

The production ISO has one production Limine entry named `NOVA OS`, one kernel
`/boot/limine/nova-kernel`, the tracked Limine UEFI payloads, the generated boot
catalog and the explicit runtime-asset allowlist. Limine uses `timeout: 0` and
`default_entry: 1`, so the single entry starts automatically without a menu
wait or input. Installed systems differ: the native installer validates the
source ISO Limine configuration and writes a generated two-entry A/B
configuration on the target ESP with `/boot/limine/nova-kernel` (slot A) and
`/boot/limine/nova-kernel-b` (slot B). The ISO itself does not carry the
installed A/B configuration or the slot B kernel file.

The tree has the eight static/runtime files, nine signed `.nexe` executables
and six signed `.npkg` package records, plus the generated `boot.catalog`
(24 files). The nine signed executables are inspected from the ISO and their
Ed25519 signatures are validated by the build; the tree contains no
`runtime-logs/` directory, sample log or log policy file.

The table rows list the current 24-file layout:

| Field | Value |
| --- | --- |
| ISO path | `build/testing/nova-os-uefi-candidate.iso` |
| ISO size and SHA-256 | Read the current values from `build/testing/nova-os-uefi-candidate.json` and `.iso.sha256` after each clean rebuild. Migration baseline from the 2026-12-17 stabilization build: 10,110,976 bytes; SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`. |
| Source commit and clean state | Read `source_commit` and `source_dirty` from the current manifest; it must be `source_dirty: false` for a clean committed build. Migration baseline: `606de54701898a11af4f5f0883afc753a04b5429`; `source_revision_start` and `source_revision_end` both clean in that manifest. |
| Manifest kind | `production-iso` |
| Manifest boot entries | Exactly one entry: key `normal`, label `NOVA OS`, kernel `nova-kernel`, features `[]` |
| Manifest runtime assets | The four allowlisted runtime paths with source, size and SHA-256 |
| Volume ID | `NOVA_OS` |
| Boot record | El Torito, UEFI |

At migration the testing candidate in `build/testing/` was the clean build
from source `606de54701898a11af4f5f0883afc753a04b5429` (`source_dirty: false`),
which passed all seven tests in the sequential QEMU suite; its validation
record is `build/testing/nova-os-uefi-candidate.validation.json`. Later clean
rebuilds update the testing ISO, manifest, checksum and validation record
together; the manifest next to the ISO is authoritative. The candidate is a
testing artifact, not a public production release, and is **not promoted**. A
working-build candidate can carry `source_dirty: true`; do not treat a dirty or
unvalidated candidate as a clean or promoted artifact.

## Files in the production ISO

| Path in ISO | Type | Purpose | Included by | Source or provenance |
| --- | --- | --- | --- | --- |
| `EFI/BOOT/BOOTX64.EFI` | Bootloader | UEFI x86-64 Limine bootloader loaded by firmware from the EFI system partition path | `_stage_static()` copies `tools/limine/BOOTX64.EFI` | Limine 12.11.3 prebuilt binary tracked in `tools/limine/` |
| `boot/limine-uefi-cd.bin` | Bootloader | Limine UEFI CD boot image used as the El Torito boot image | `_stage_static()` copies `tools/limine/limine-uefi-cd.bin`; `xorriso -e` uses it | Limine 12.11.3 prebuilt binary tracked in `tools/limine/` |
| `boot/limine/limine.conf` | Configuration | Single `NOVA OS` entry, `timeout: 0`, `default_entry: 1`, `/boot/limine/nova-kernel`, 1024x768x32, serial and graphics enabled | `_stage_static()` copies `boot/limine/limine.conf` | Tracked source `boot/limine/limine.conf` |
| `boot/limine/nova-kernel` | Kernel image | Normal production kernel; no diagnostic test feature is enabled | `_build_kernel()` builds `nova-kernel` for `x86_64-unknown-none` with no test feature | `kernel/` and `crates/`; size and SHA-256 in the candidate manifest |
| `assets/audio/startup/startup-chime.wav` | Runtime asset | Original NOVA startup WAV; optional startup chime is controlled by `/system/startup-sound` and is off by default | Explicit `ISO_RUNTIME_ASSETS` allowlist in `core/project.py` and `core/build.py` | `assets/audio/startup/startup-chime.wav`, 384,044 bytes, SHA-256 `d3abc727c9794e97381be4351ac3db801656fa3bfecf2a4be48e73007ee3da0e` |
| `assets/fonts/spleen/spleen-8x16.bdf` | Runtime asset | Spleen 8x16 bitmap font for the native Terminal and startup renderer | Explicit allowlist | `assets/fonts/spleen/spleen-8x16.bdf`, 157,232 bytes, SHA-256 `f74bbf03d508791629f3b0ba37926851a7c5cd78f4fc069e7a270447d82c48dd` |
| `assets/fonts/spleen/LICENSE` | Runtime asset | Spleen font licence notice | Explicit allowlist | `assets/fonts/spleen/LICENSE`, 1,306 bytes, SHA-256 `0b1249652fddc84004f06eb8376e27e0178c0f552cd001fe15cb7bb5af4a8963` |
| `assets/fonts/spleen/AUTHORS` | Runtime asset | Spleen font attribution | Explicit allowlist | `assets/fonts/spleen/AUTHORS`, 97 bytes, SHA-256 `be3bbf507efb0befa8d464289467f081238adf9e25dd4a7e7b959fdea9a006f8` |
| `startup.nexe` | Signed native executable | Startup overlay/application at the ISO root; supervisor still launches the embedded startup image and the root file is the genuine signed artifact | `_build_nexe_artifacts()` then staged/validated by `_validate_iso_staging()` and `_validate_iso_nexe_artifacts()` | Exported startup ELF payload wrapped by `nova-nexe` and signed with the external development key; record in manifest `nexe_artifacts` |
| `system/setup.nexe` | Signed native executable | First-run setup application | Same signed `.nexe` pipeline | Exported setup payload wrapped and signed; manifest record |
| `system/installer.nexe` | Signed native executable | Native installer application | Same signed `.nexe` pipeline | Exported installer payload wrapped and signed; manifest record |
| `system/apps/org.nova.terminal.nexe` | Signed native executable | Terminal application | Same signed `.nexe` pipeline | Exported Terminal payload wrapped and signed; manifest record |
| `system/apps/org.nova.settings.nexe` | Signed native executable | Settings application | Same signed `.nexe` pipeline | Exported Settings payload wrapped and signed; manifest record |
| `system/apps/org.nova.help.nexe` | Signed native executable | Help application | Same signed `.nexe` pipeline | Exported Help payload wrapped and signed; manifest record |
| `system/apps/org.nova.files.nexe` | Signed native executable | Files application | Same signed `.nexe` pipeline | Exported Files payload wrapped and signed; manifest record |
| `system/apps/org.nova.system-monitor.nexe` | Signed native executable | System Monitor application | Same signed `.nexe` pipeline | Exported System Monitor payload wrapped and signed; manifest record |
| `system/apps/org.nova.package-manager.nexe` | Signed native executable | Package Manager application | Same signed `.nexe` pipeline | Exported Package Manager payload wrapped and signed; manifest record |
| `system/packages/org.nova.terminal.npkg` | Signed package record | Package metadata and signed executable digest for Terminal | `_build_nexe_artifacts()` packages allowlisted apps | `nova-npkg` signed package; manifest record includes path, digest and signature |
| `system/packages/org.nova.settings.npkg` | Signed package record | Package metadata and signed executable digest for Settings | Same package pipeline | Same; manifest record |
| `system/packages/org.nova.help.npkg` | Signed package record | Package metadata and signed executable digest for Help | Same package pipeline | Same; manifest record |
| `system/packages/org.nova.files.npkg` | Signed package record | Package metadata and signed executable digest for Files | Same package pipeline | Same; manifest record |
| `system/packages/org.nova.system-monitor.npkg` | Signed package record | Package metadata and signed executable digest for System Monitor | Same package pipeline | Same; manifest record |
| `system/packages/org.nova.package-manager.npkg` | Signed package record | Package metadata and signed executable digest for Package Manager | Same package pipeline | Same; manifest record |
| `boot.catalog` | ISO boot metadata | El Torito boot catalog generated by `xorriso` | Allowed by `ISO_GENERATED_FILES` | Generated in the ISO, not a tracked repository file |

Each `.nexe` file is a genuine `NEXE` container with a signed header around the
compiled ring-3 ELF payload; files are not renamed ELF or Windows binaries. The
build verifies the extracted ISO artifacts with the trust policy before it
accepts the ISO. UEFI does not execute root `startup.nexe` directly: Limine
loads the kernel. During the build, the signed packaging output for startup,
setup, installer, Terminal, Files, Settings, System Monitor, Package Manager,
Help and the window-test is embedded into the kernel; at spawn the kernel
verifies the container (Ed25519 signature against `assets/trust/nova-dev-root.pub`,
purpose, metadata length and payload SHA-256) and loads only the verified
payload. Clean-ISO runtime logs show verified spawns for startup, the six
applications and window-test. The embedded `setup.nexe` and `installer.nexe`
containers pass build signature validation, but their signed spawn path was not
exercised on the clean ISO because the fixtures carry the setup-complete marker
and the installer needs two attached disks. The ring-3 supervisor, storage,
audio, network, runtime-log, update, recovery, display, settings, accounts,
package and other trusted services remain embedded service images. The ISO
itself does not use a disk-backed `.nexe` path; its copies are verified
packaging artifacts, not a second boot path on the ISO. On installed disks the
kernel loads disk-backed signed `.nexe` files from the booted slot directory
(`/slots/a` or `/slots/b`) first, then the base `/system` path.
The storage probe is not embedded in the production kernel and is compiled only
in the isolated `storage-probe-test` diagnostic build. The ISO also contains ISO9660, Rock Ridge, Joliet and El Torito
metadata around these files.

## Build process that includes these files

`core/build.py` performs these steps:

1. Checks required files, including the allowlisted runtime sources, and Rust
   formatting. Builds reuse the existing `target/` directory.
2. Creates the staging tree under `build/testing/iso-root/` and copies the
   three static files with `_stage_static()`: `EFI/BOOT/BOOTX64.EFI`,
   `boot/limine-uefi-cd.bin` and `boot/limine/limine.conf`.
3. Copies the four explicit runtime assets from `ISO_RUNTIME_ASSETS` into the
   same paths under the staging root.
4. Builds one normal `nova-kernel` for `x86_64-unknown-none` and copies it to
   `boot/limine/nova-kernel`.
5. Exports the ring-3 ELF payloads and builds the nine signed `.nexe` files and
   six signed `.npkg` package records with `nova-nexe` and `nova-npkg`, using the
   external development signing key supplied through `NOVA_DEV_SIGNING_KEY`.
6. Runs `_validate_iso_staging()` against the exact allowlist. Any extra file
   fails the build. The production kernel is also scanned for forbidden
   diagnostic markers.
7. Runs `xorriso -as mkisofs -R -r -J -V NOVA_OS -e boot/limine-uefi-cd.bin
   -no-emul-boot` to generate the candidate ISO.
8. Runs `_validate_iso_files()`, `_validate_iso()` and
   `_validate_iso_nexe_artifacts()` against files extracted from the ISO to check
   the exact file list, the single `NOVA OS` Limine entry, the normal kernel
   path, runtime assets, signed `.nexe`/`.npkg` signatures and UEFI El Torito
   record.
9. Keeps the replaced current ISO and its checksum, manifest and validation
   record as the previous testing files in `build/testing/`, promotes the new
   validated ISO to `build/testing/nova-os-uefi-candidate.iso`, and writes the
   checksum and `production-iso` manifest with runtime-asset and signed-artifact
   records.

The staging tree is disposable output under the ignored `build/` directory.
The build never writes `build/production/` or `build/known good ISO/`.

## Isolated diagnostic images

Diagnostic tests are not packaged in the production ISO. The harness calls
`core/build.py::build_diagnostic_iso(entry_key, output_root)` under a temporary
directory outside the repository. That function builds one kernel with the
requested diagnostic feature, writes a single-entry `timeout: 0` Limine
configuration for it, validates a diagnostic-only staging allowlist, creates
an ISO and removes the temporary tree after the test.

The diagnostic definitions live in `core/project.py::DIAGNOSTIC_ENTRIES`:

| Diagnostic key | Kernel feature | Extra QEMU input |
| --- | --- | --- |
| `storage_probe` | `storage-probe-test` | Disposable eight-partition FAT disk fixture (five mounted, two unrecognized, one slot-limit) |
| `storage_write` | `storage-write-test` | Disposable FAT32+NovaFS disk with three boots (stream/verify, reboot persistence, `blkdebug` flush-fault) |
| `exception` | `exception-test` | None |
| `page_fault` | `page-fault-test` | None |
| `block` | `block-test` | Disposable read-only GPT/FAT disk on an i440fx machine |

The `driver` and `dma` tests boot the production `nova-kernel` with an
emulated QEMU `edu` device; they do not have separate diagnostic kernels. The
eight sequential suite tests are `normal`, `storage_probe`, `storage_write`,
`exception`, `page_fault`, `block`, `driver` and `dma`.

## Files that are not in the ISO

These tracked or generated items are deliberately absent:

- `tools/ovmf/`: OVMF firmware is passed to QEMU by the host test harness; it
  is not ISO content.
- `assets/branding/`, `assets/badges/`, `assets/fonts/README.md`,
  `assets/fonts/spleen/README.md`, `documentation/`, `media/`, `README.md` and
  other repository files.
- Limine licence and README files in `tools/limine/`.
- Diagnostic kernels, the storage probe, test probes, staging trees, manifests,
  checksums, logs and validation records under `build/`.
- `boot/limine/nova-kernel-exception`, `nova-kernel-page-fault`,
  `nova-kernel-block` and `nova-kernel-storage-probe`; those images exist only
  in temporary diagnostic builds outside the repository.

## Verification notes

- `xorriso -indev build/testing/nova-os-uefi-candidate.iso -find / -type f`
  reports the 23 staged files listed above and `boot.catalog`.
- `core/build.py` validates the exact staged file list, the single `NOVA OS`
  entry in `/boot/limine/limine.conf`, the single `/boot/limine/nova-kernel`
  path, the required runtime assets and the signed `.nexe`/`.npkg` artifacts
  extracted from the ISO before replacing the candidate.
- CI stages the existing external development signing key from the repository
  secret `NOVA_DEV_SIGNING_KEY` into the runner temporary directory and passes
  its path to the build; no private key is committed to the repository.
- The production normal QEMU test attaches no disk and verifies the real
  no-device storage state; it rejects storage-probe markers and legacy ATA,
  storage, GPT, partition and FAT test markers on ordinary boot.
- The `storage_probe` diagnostic test boots its own temporary ISO with the
  disposable eight-partition disk fixture and expects the storage probe to
  report `volumes=5 dirs=4 reads=10 negative=30` and the partition-state line
  `partitions=8 mounted=5 unrecognized=2 slot_limit=1` while the production ISO
  remains unchanged. The `storage_write` diagnostic test uses its separate
  six-partition writable FAT32/NovaFS fixture across three boots.

[Back to top](#nova-os-iso-contents)
