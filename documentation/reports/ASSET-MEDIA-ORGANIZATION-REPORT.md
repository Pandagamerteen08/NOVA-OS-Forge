# Asset and media organization report

**Date:** 2026-12-12; updated 2026-12-16.
**Scope:** `assets/`, `media/` and every repository path that can depend on
them.
**Status:** Original organization changes are in the repository. The 2026-12-16
update adds the first genuine evidence screenshot and capture helper.

## 1. Initial repository organization

The audit started from `main` at `ff081d6`. The local tree was clean.

```text
assets/
├── .gitkeep
├── fonts/.gitkeep
├── icons/.gitkeep
├── sounds/.gitkeep
├── themes/.gitkeep
└── wallpapers/.gitkeep

media/
├── .gitkeep
├── architecture/.gitkeep
├── boot/.gitkeep
├── branding/.gitkeep
├── diagrams/.gitkeep
├── graphics/.gitkeep
├── hardware/.gitkeep
└── screenshots/.gitkeep
```

`assets/` and `media/` contained no binary files. Every directory was held
only by `.gitkeep`.

## 2. Problems identified

1. `media/screenshots/` had no categories for the media that the project
   expects to collect.
2. There was no `media/videos/` tree, so recordings had no defined home.
3. `media/boot/` and `media/graphics/` were broad, empty categories. They
   overlapped the new screenshot and video categories and had no stated
   distinction.
4. `assets/` had no home for distributable logos and wordmarks.
5. `assets/` had no home for runtime cursors.
6. The README described `media/` as "placeholders only" and did not mention
   `assets/`.
7. The repository standards listed `assets/` as a reserved directory even
   though tracked placeholder files already existed.
8. There was no written rule for choosing `assets/branding/` or
   `media/branding/`.
9. `.gitattributes` did not mark common audio, font, cursor or extra image and
   video formats as binary.

## 3. Existing directory purpose and contents

| Directory | Purpose before the audit | Actual contents |
| --- | --- | --- |
| `assets/` | Future runtime assets | `.gitkeep` only |
| `assets/fonts/` | Future fonts | `.gitkeep` only |
| `assets/icons/` | Future UI icons | `.gitkeep` only |
| `assets/sounds/` | Future sound files | `.gitkeep` only |
| `assets/themes/` | Future themes | `.gitkeep` only |
| `assets/wallpapers/` | Future wallpapers | `.gitkeep` only |
| `media/` | Project visual material | `.gitkeep` only |
| `media/architecture/` | Architecture visuals | `.gitkeep` only |
| `media/boot/` | Boot visuals | `.gitkeep` only |
| `media/branding/` | Branding presentation material | `.gitkeep` only |
| `media/diagrams/` | Diagrams | `.gitkeep` only |
| `media/graphics/` | General graphics | `.gitkeep` only |
| `media/hardware/` | Hardware photos and evidence | `.gitkeep` only |
| `media/screenshots/` | Screenshots | `.gitkeep` only |

No image, audio, font, cursor or video file existed outside `build/`,
`target/` or the vendored tool payloads.

## 4. Final recommended directory structure

```text
assets/
├── .gitkeep
├── branding/.gitkeep
├── cursors/.gitkeep
├── fonts/.gitkeep
├── icons/.gitkeep
├── sounds/.gitkeep
├── themes/.gitkeep
└── wallpapers/.gitkeep

media/
├── architecture/.gitkeep
├── branding/.gitkeep
├── diagrams/.gitkeep
├── hardware/.gitkeep
├── screenshots/
│   ├── applications/.gitkeep
│   ├── boot/boot-normal.png
│   ├── desktop/.gitkeep
│   ├── hardware/.gitkeep
│   ├── installer/.gitkeep
│   └── settings/.gitkeep
└── videos/
    ├── boot/.gitkeep
    ├── demonstrations/.gitkeep
    ├── desktop/.gitkeep
    ├── development/.gitkeep
    └── installer/.gitkeep
```

Placeholder markers are removed from populated subtrees under the repository
`.gitkeep` rule (tracked content only; ignored files do not count; never remove
`.gitignore`). The `media/screenshots/boot/` entry holds genuine QEMU evidence.

The existing `media/architecture/`, `media/diagrams/` and `media/hardware/`
directories stay. Their purposes are now distinct:

- `architecture/`: system architecture overview visuals.
- `diagrams/`: specific block, flow and state diagrams.
- `hardware/`: hardware photos, inventory images and physical test evidence.
- `screenshots/hardware/`: operating-system screenshots of hardware
  information, when such a screen exists.

## 5. Directories created

| Directory | Purpose |
| --- | --- |
| `assets/branding/` | Canonical logos, wordmarks, symbols and approved exports |
| `assets/cursors/` | Runtime mouse cursors and cursor themes |
| `media/screenshots/applications/` | Application screenshots |
| `media/screenshots/boot/` | Boot sequence screenshots |
| `media/screenshots/desktop/` | Desktop and shell screenshots |
| `media/screenshots/hardware/` | OS hardware-information screenshots |
| `media/screenshots/installer/` | Installer screenshots |
| `media/screenshots/settings/` | Settings screenshots |
| `media/videos/` | Recorded project media |
| `media/videos/boot/` | Boot recordings |
| `media/videos/demonstrations/` | Short feature demonstrations |
| `media/videos/desktop/` | Desktop recordings |
| `media/videos/development/` | Development recordings and evidence |
| `media/videos/installer/` | Installation recordings |

Each newly created directory was initially held by a `.gitkeep` file because
it had no content. Under the current repository rule, a directory whose tracked
subtree has meaningful tracked content does not keep a redundant `.gitkeep`;
ignored files do not count, and `.gitignore` is never removed.

## 6. Directories renamed or relocated

None.

## 7. Files moved

None. There were no asset or media files to move.

## 8. Files removed

| Path | Reason |
| --- | --- |
| `media/boot/.gitkeep` | The empty category overlapped `media/screenshots/boot/` and `media/videos/boot/` |
| `media/graphics/.gitkeep` | The broad empty category overlapped `media/diagrams/`, `media/branding/` and screenshots |

No binary asset was removed. The two removed files were empty placeholders.

## 9. Dependent path updates

Searches covered tracked text for `assets/`, `media/`, `include_bytes!`,
`include_str!`, image and audio extensions, PowerShell, Python, Cargo
manifests, Cargo build scripts, installer files, ISO tooling, CI workflows,
VS Code files and documentation.

| Area | Result |
| --- | --- |
| Cargo manifests | No asset path |
| Rust compile-time includes | No `include_bytes!` or asset `include_str!` |
| Rust runtime lookup | No asset path |
| Build scripts | No asset copy or package step |
| PowerShell tooling | No asset path |
| Python tooling | No asset path |
| Installer | Empty scaffolding; no asset path |
| ISO construction | Kernel, Limine and OVMF only; no asset path |
| CI workflows | No asset path |
| VS Code tasks | No asset path |
| `.gitignore` | No asset or media rule |
| `.gitattributes` | Binary rules extended for asset formats |
| README | Repository layout descriptions updated |
| Repository standards | Asset and media rules added; reserved list corrected |
| Documentation index | Report entry added |

Historical CHANGELOG entries still name `media/boot/` and `media/graphics/`.
They are dated records and were not rewritten.

## 10. Cargo and build-system changes

None. No crate consumes an asset. The new directories do not add a build-time
dependency or an asset pipeline.

## 11. Installer and ISO packaging changes

None. `installer/` contains only placeholder directories. The ISO build copies
the kernel, Limine and OVMF payloads. It does not copy `assets/` or `media/`.

## 12. CI and tooling changes

CI still has no asset or media path. The 2026-12-16 update adds
`core/capture_evidence.py` as a local helper for genuine QEMU framebuffer
captures. It copies the OVMF variable store to a temporary file and does not
modify the tracked firmware or media inputs.

## 13. Documentation changes

- `README.md` now describes `assets/` and `media/`.
- `documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md` now
  lists both directories, removes `assets/` from the reserved list, and states
  the asset and media rules.
- `documentation/README.md` links this report.
- This report records the audit.

## 14. `assets/branding/` versus `media/branding/`

| Directory | Holds |
| --- | --- |
| `assets/branding/` | Official runtime or distributable identity: logos, symbols, wordmarks and approved exports |
| `media/branding/` | Presentation material: promotional compositions, design history, comparisons and archived brand documentation |

The rule is:

1. Keep one canonical copy of a logo or wordmark in `assets/branding/`.
2. Put a derived promotional composition in `media/branding/`.
3. Do not keep a second raw copy in `media/branding/`.

Both directories are empty today. No file was moved because no branding file
exists.

## 15. `audio/` versus `assets/sounds/`

The distinction stays:

- `audio/` is source code for codecs, core, devices, effects, mixing, spatial
  and streaming. It contains no sound files.
- `assets/sounds/` is for actual sound files used by NOVA.

No audio file exists today. No source directory was moved.

## 16. Screenshot and video organization

Screenshots use `media/screenshots/<area>/` with the areas `applications`,
`boot`, `desktop`, `evidence`, `hardware`, `installer` and `settings`.
The `evidence` area holds labeled verbatim log-excerpt PNGs that are clearly
identified as rendered output, not display screenshots.

Videos use `media/videos/<area>/` with the areas `boot`, `demonstrations`,
`desktop`, `development` and `installer`.

A genuine QEMU framebuffer screenshot now exists at
`media/screenshots/boot/boot-normal.png`, captured from the booted candidate
ISO with the QEMU monitor `screendump` command through
`core/capture_evidence.py` after the serial marker
`[GRAPHICS] NOVA screen rendered.` appeared. Additional labeled verbatim
log-excerpt images for process scheduling, FPU/SSE isolation, lifecycle
reaping, syscall validation, interrupts/keyboard and memory failure-injection
tests are in `media/screenshots/evidence/`. The images show the 1024x768 NOVA OS
boot screen or saved log text and are QEMU/host-output evidence only; they are
not physical-hardware evidence. No mockup or reconstructed result was added.
The [evidence index](EVIDENCE-INDEX.md) records sources and hashes. Other
screenshot and video categories remain empty placeholders. The `.gitkeep` rule
applies: remove a marker when its tracked subtree has meaningful tracked
content; ignored files do not count, and `.gitignore` is never removed.

Large recordings are not configured for Git LFS. Store a recording in Git only
when it is small and stable. Use GitHub Releases for large demonstrations. Add
LFS only after the need is measured.

## 17. Naming and format conventions

- Directory names: lowercase, hyphen-separated.
- File names: lowercase kebab-case, descriptive, no spaces, no version suffix.
- Screenshots: PNG. Include a date only for time-sensitive evidence, for
  example `boot-topology-20261212.png`.
- Diagrams and logos: SVG when the source is vector; PNG for rendered exports.
- Photos: JPEG or PNG.
- Icons: SVG preferred; PNG for raster-only icons.
- Audio: WAV for masters and effects; OGG for runtime music or effects. MP3 is
  not a preferred source format.
- Video: MP4 with H.264 for broad playback, or WebM with VP9 for smaller web
  files.
- Fonts: TTF or OTF with the licence text recorded in `LICENSES.md` or the font
  directory.
- Keep one canonical asset. Do not add near-duplicate names such as
  `logo-final`, `logo-new` or `logo-v2`.

## 18. Remaining inconsistencies

- `assets/` is still a scaffold with no runtime assets. `media/` now has one
  genuine QEMU boot screenshot and placeholders for the other categories.
- There is no `localization/` directory. Translated text is not a binary asset
  category; add a top-level `localization/` tree when catalogs exist.
- No `media/videos/` file exists yet, so Git LFS and release storage are
  decisions for later.
- Historical CHANGELOG entries mention the old `media/boot/` and
  `media/graphics/` categories. They were not rewritten.
- The repository standards previously said `crates/` had 17 members. It now
  states 19, matching the current workspace.

## 19. Validation results

Validation ran on the working tree after the original 2026-12-12 organization
changes:

| Check | Result |
| --- | --- |
| Directory names | All lowercase |
| Stale path search | No active reference to `media/boot/` or `media/graphics/` |
| `cargo fmt --all -- --check` | Pass |
| `cargo test --workspace` | 399 passed, 0 failed |
| `python scripts/core/cli.py verify` | Pass |
| `python scripts/core/cli.py languages --check` | Pass |
| `git diff --check` | Pass |

The original audit did not build an ISO because no build input changed. The
ISO and installer path searches found no asset reference. Current repository
validation for the 2026-12-16 update is recorded in `CHANGELOG.md` and
`documentation/reports/KERNEL-COMPLETION-REPORT.md`; final artifact and CI
results are recorded after the final clean build and push.

## Path changes

| Previous path | New path | Reason | References updated |
| --- | --- | --- | --- |
| `media/boot/` | `media/screenshots/boot/` and `media/videos/boot/` | Split static and video boot media | None required; only empty placeholders existed |
| `media/graphics/` | Removed | Broad category overlapped diagrams, branding and screenshots | None required; only an empty placeholder existed |
| None | `assets/branding/` | Canonical runtime branding assets | README, standards, this report |
| None | `assets/cursors/` | Runtime cursors | README, standards, this report |
| None | `media/screenshots/<area>/` | Screenshot taxonomy | README, standards, this report |
| None | `media/videos/<area>/` | Recording taxonomy | README, standards, this report |

[Back to top](#asset-and-media-organization-report)
