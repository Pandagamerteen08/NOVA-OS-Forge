# Asset and media organization report

**Date:** 2026-12-16 (supersedes the 2026-12-12 report).
**Scope:** `assets/`, `media/` and every repository path that depends on them.
**Status:** Complete for the current evidence set. Branding remains under
`assets/`; `media/` follows the canonical screenshots, videos, diagrams and
evidence structure.

## 1. Current structure

```text
assets/
├── branding/nova-mark.svg
├── badges/*.svg
└── cursors/ fonts/ icons/ sounds/ themes/ wallpapers/  (placeholders)

media/
├── README.md
├── screenshots/
│   ├── boot/boot-normal.png        genuine QEMU framebuffer capture
│   ├── terminal/                   placeholder
│   ├── desktop/ applications/ settings/ hardware/   placeholders
├── videos/
│   └── boot/ terminal/ desktop/ demonstrations/ development/  placeholders
├── diagrams/
│   └── architecture/ boot/ kernel/ memory/ processes/ storage/ graphics/ networking/  placeholders
└── evidence/
    ├── logs/                        five rendered QEMU serial excerpts
    ├── test-results/                one rendered host-test excerpt
    └── validation/                  placeholder
```

`media/README.md` records the layout, evidence rules, provenance and licence.
Branding is canonical only in [`assets/branding/`](../../assets/branding/README.md);
there is no `media/branding/` directory and it must not be recreated.

## 2. Changes made in this pass

1. **Created the required categories:** `media/screenshots/terminal/`,
   `media/videos/terminal/`, all eight `media/diagrams/<subsystem>/` categories,
   and `media/evidence/{logs,test-results,validation}/`.
2. **Moved log excerpts out of screenshots:** five rendered QEMU serial
   excerpts moved from `media/screenshots/evidence/` to `media/evidence/logs/`.
   The rendered host-test excerpt moved to
   `media/evidence/test-results/memory-failure-injection-tests.png`.
3. **Removed obsolete categories and placeholders:** removed
   `media/screenshots/evidence/` (empty after the move), `media/architecture/`,
   `media/branding/`, `media/hardware/`, `media/screenshots/installer/`,
   `media/videos/installer/`, the loose `media/videos/.gitkeep` and the root
   `media/diagrams/.gitkeep`. No tracked content was lost.
4. **Checked existing images:** all seven PNG files are genuine, useful and
   non-duplicated. The boot capture shows the real 1024x768 NOVA boot screen
   from QEMU/OVMF. The six excerpt images match their described log/test output.
5. **Refreshed the boot screenshot provenance:** recaptured
   `media/screenshots/boot/boot-normal.png` from the final clean candidate ISO
   built from `6bc1900` (SHA-256
   `b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`). The
   framebuffer bytes and image SHA-256 are identical to the earlier capture, so
   the file was not duplicated.
6. **Added provenance tracking:** added `media/README.md` and updated
   [`EVIDENCE-INDEX.md`](EVIDENCE-INDEX.md) with exact paths, capture commands,
   source hashes and QEMU/OVMF labels.
7. **Updated affected references:** `README.md`, `CHANGELOG.md`,
   `documentation/README.md`, `documentation/reports/EVIDENCE-INDEX.md`,
   `documentation/architecture/REPOSITORY-STRUCTURE.md`,
   `documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md`, this
   report, and the generated line-count report.

## 3. Evidence classification and limits

| Image | Kind | Provenance / label |
| --- | --- | --- |
| `screenshots/boot/boot-normal.png` | Real QEMU framebuffer capture | `core/capture_evidence.py` + QEMU monitor `screendump` from the clean candidate ISO built from `6bc1900`. QEMU/OVMF evidence only, not physical hardware. |
| `evidence/logs/process-scheduling-log.png` | Rendered verbatim QEMU serial excerpt | Normal-entry serial log from the 2026-12-15/16 interim worktree run. Not a UI screenshot; QEMU/OVMF only. |
| `evidence/logs/fpu-sse-isolation-log.png` | Rendered verbatim QEMU serial excerpt | Same interim normal-entry serial log. |
| `evidence/logs/process-lifecycle-log.png` | Rendered verbatim QEMU serial excerpt | Same interim normal-entry serial log. |
| `evidence/logs/syscall-validation-log.png` | Rendered verbatim QEMU serial excerpt | Same interim normal-entry serial log. |
| `evidence/logs/interrupt-keyboard-log.png` | Rendered verbatim QEMU serial excerpt | Same interim normal-entry serial log. |
| `evidence/test-results/memory-failure-injection-tests.png` | Rendered verbatim host-test excerpt | `cargo test -p nova-memory` output from the Windows development host. |

No image is a mockup, reconstruction or hardware photograph. Source logs for the
excerpt images were local ignored build artifacts and the images are retained as
labeled records of those capture runs. The QEMU boot capture is from the final
candidate; its bytes match the earlier screenshot.

## 4. Rules for future media

- **Branding:** only in `assets/branding/`, never in `media/`.
- **Screenshots:** under `media/screenshots/<category>/`; no loose files in
  `media/`, `media/screenshots/` or `media/videos/`.
- **Videos:** under `media/videos/<category>/`.
- **Diagrams:** under `media/diagrams/<subsystem>/`, labeled conceptual, with
  author, licence and source recorded. No diagrams exist yet; do not add
  decorative images to increase the count.
- **Evidence:** log excerpts under `media/evidence/logs/`, test-result excerpts
  under `media/evidence/test-results/`, validation records under
  `media/evidence/validation/`.
- **Provenance:** record the source command, ISO size/SHA-256 and source commit
  for QEMU evidence; label QEMU evidence clearly as QEMU/OVMF, not physical
  hardware. Never fabricate a screenshot, log or hash.
- **Duplicates:** keep one canonical file and link it. Use lowercase-kebab-case
  file names with no spaces or version suffixes.
- **Licence:** NOVA-authored media is CC BY 4.0. Third-party media needs a
  recorded licence and notice; none is present today.

## 5. Validation and remaining limits

Validation for this organization pass is recorded in [`CHANGELOG.md`](../../CHANGELOG.md):
repository verification, internal links, Markdown lint, language summary and
line-count report checks are rerun after staging the moved and added files.
Historical rows that mention old media paths in dated reports are not current
guidance.

Remaining limits:

- No terminal, desktop or application screenshots exist because those features
  are not implemented.
- No videos or conceptual diagrams exist yet; their category directories are
  placeholders.
- The six log/test excerpt images are historical records from earlier capture
  runs, not regenerated from the final candidate log.
- Large recordings are not configured for Git LFS; add storage policy only when
  a real recording exists.

[Back to top](#asset-and-media-organization-report)
