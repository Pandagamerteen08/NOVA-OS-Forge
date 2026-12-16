# Asset and media organization report

**Date:** 2026-12-16 (supersedes the earlier media organization report).
**Scope:** `assets/`, `media/` and every repository path that depends on them.
**Status:** Complete for the current evidence set. Branding remains under
`assets/`; `media/` follows the canonical screenshots, videos, diagrams and
evidence structure.

## 1. Current structure

```text
assets/
├── branding/nova-mark.svg
├── badges/
│   ├── README.md, data.json
│   ├── static/             15 static custom NOVA SVGs
│   └── generated/          15 GitHub-backed custom NOVA SVGs
└── cursors/ fonts/ icons/ sounds/ themes/ wallpapers/  (placeholders)

media/
├── README.md
├── screenshots/
│   ├── boot/boot-normal.png                    genuine QEMU capture
│   ├── terminal/terminal-qemu-ovmf.png        genuine QEMU capture
│   ├── terminal/terminal-help-qemu-ovmf.png   genuine QEMU capture
│   ├── terminal/terminal-commands-qemu-ovmf.png genuine QEMU capture
│   └── desktop/ applications/ settings/ hardware/  placeholders
├── videos/
│   └── boot/ terminal/ desktop/ demonstrations/ development/  placeholders
├── diagrams/
│   ├── architecture/    Terminal architecture and syscall boundary (2 SVGs)
│   ├── graphics/        display ownership (1 SVG)
│   ├── kernel/          keyboard ownership and event flow (1 SVG)
│   ├── memory/          memory information flow (1 SVG)
│   ├── processes/       process lifecycle and cleanup (1 SVG)
│   └── boot/ networking/ storage/  placeholders
└── evidence/
    ├── logs/            complete serial log + five historical excerpts
    ├── test-results/    host/Python test output + one historical excerpt
    └── validation/      candidate manifest + six-entry QEMU validation JSON
```

`media/README.md` records the layout, naming conventions, evidence rules,
provenance and licence. Branding is canonical only in
[`assets/branding/`](../../assets/branding/README.md); there is no
`media/branding/` directory and it must not be recreated. Custom badge SVGs
remain under `assets/badges/`, not under `media/`.

## 2. Changes made in this pass

1. **Moved and recaptured the Terminal screenshot:** the stale ABI `0x040f`
   image in the boot category was removed. A genuine ABI `0x0410` capture from
   the clean candidate ISO is now at
   `media/screenshots/terminal/terminal-qemu-ovmf.png`.
2. **Added current Terminal command captures:**
   `media/screenshots/terminal/terminal-help-qemu-ovmf.png` shows all ten
   registered commands, and
   `media/screenshots/terminal/terminal-commands-qemu-ovmf.png` shows real
   `system`, `memory`, `processes` and `uptime` output from the same candidate.
3. **Recaptured the boot screenshot:** `media/screenshots/boot/boot-normal.png`
   now comes from the clean candidate built from `1af5432`; its bytes are
   unchanged from the earlier capture.
4. **Added six conceptual diagrams:** Terminal architecture, Terminal syscall
   boundary, display ownership, keyboard ownership/event flow, memory
   information flow and process lifecycle. Each is labeled conceptual in its
   `<title>`, `<desc>` and caption; none is a screenshot.
5. **Added real nonvisual evidence:** the exact candidate manifest and
   six-entry QEMU validation JSON, the complete normal-entry serial log, the
   complete workspace host-test output and the complete Python tooling test
   output are tracked under `media/evidence/`. Labels and SHA-256 values are in
   [`EVIDENCE-INDEX.md`](EVIDENCE-INDEX.md).
6. **Removed unnecessary placeholders:** removed
   `media/screenshots/terminal/.gitkeep` and
   `media/evidence/validation/.gitkeep` now that those folders have tracked
   content. Empty categories keep one `.gitkeep`.
7. **Added offline media validation:** `core/media.py` and `core/test_media.py`
   check image signatures, SVG safety and conceptual labels, alt text, image
   paths, duplicate media, placeholder hygiene and index coverage. `nova verify`
   runs the check.
8. **Updated affected documentation:** root `README.md`, `PROJECT-STATUS.md`,
   `ROADMAP.md`, `CHANGELOG.md`, `documentation/README.md`,
   `documentation/reports/EVIDENCE-INDEX.md`, `documentation/development/ISO-ARTIFACT-MANAGEMENT.md`,
   `documentation/development/EVIDENCE-LABELS.md`,
   `documentation/testing/TESTING-STRATEGY.md`,
   `documentation/hardware/HARDWARE-VALIDATION-CHECKLIST.md`,
   `documentation/terminal/TERMINAL-IMPLEMENTATION.md`,
   `documentation/desktop/DESKTOP.md`, subsystem documents and the generated
   line-count report.
9. **No video added:** static screenshots, complete serial logs and structured
   test records show the current behavior; no short recording adds essential
   evidence. Video category folders remain placeholders.

## 3. Evidence classification and limits

- The four screenshots under `media/screenshots/` are genuine QEMU/OVMF
  framebuffer captures from the clean candidate ISO built from `1af5432`
  (23,191,552 bytes, SHA-256
  `48e07d2617e620007a59ae850a08f57baad8a05791c6e732f7811f37c66b4d2a`). They are
  not physical-hardware evidence.
- The six conceptual diagrams are original NOVA vector artwork under CC BY 4.0.
  They explain implemented systems or limits and do not claim runtime proof.
- The complete logs and test outputs are exact copies of real local runs. The
  six older PNG excerpt images under `media/evidence/` remain labeled historical
  records, not current-candidate evidence.
- The candidate remains unpromoted. The known-good ISO is unchanged at
  18,962,432 bytes, SHA-256
  `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
- Physical hardware validation is **NOT RUN**.

## 4. Rules for future media

- **Branding and badges:** branding only in `assets/branding/`; custom badges
  only in `assets/badges/`.
- **Screenshots:** under `media/screenshots/<category>/`; no loose files in
  `media/` or category roots.
- **Videos:** optional, under `media/videos/<category>/`; keep short (about
  5-20 seconds), compressed, at or below 5 MB where practical and never above
  10 MB without owner approval. Do not create videos just to fill folders.
- **Diagrams:** under `media/diagrams/<subsystem>/`, labeled conceptual in the
  image, metadata and caption; record author, licence and source.
- **Evidence:** prefer real text logs and JSON records over screenshots of
  text. Label QEMU evidence clearly as QEMU/OVMF, not physical hardware. Give
  every QEMU evidence item the source commit, candidate ISO size/SHA-256,
  entry, exact command and image hash.
- **Duplicates and names:** keep one canonical file and link it. Use lowercase
  kebab-case names with no spaces or version suffixes.
- **Licence:** NOVA-authored media is CC BY 4.0. Third-party media needs a
  recorded licence and notice; none is tracked today.
- **Indexes:** update `media/README.md` and `EVIDENCE-INDEX.md` in the same
  change as any media add, move or removal.

## 5. Validation and remaining limits

Validation for this pass is recorded in [`CHANGELOG.md`](../../CHANGELOG.md):
112 Python tooling tests, `nova verify` with the new media-integrity check,
internal links, badge checks, line-count report, Markdown lint, 1,201 workspace
tests and the six-entry QEMU suite passed for the clean candidate built from
`1af5432`. CI status for the current pushed commit is tracked by the validation
badges and GitHub Actions.

Remaining limits:

- No desktop, settings, application or hardware screenshots exist because
  those features are not implemented or not physically tested.
- No video is tracked; the video category folders are placeholders.
- The six rendered excerpt images are historical records from earlier capture
  runs, not regenerated from the final candidate log.
- Large recordings are not configured for Git LFS; add a storage policy only
  when a real recording exists.

[Back to top](#asset-and-media-organization-report)
