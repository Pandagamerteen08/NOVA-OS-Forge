# Asset and media organization report

**Date:** 2026-12-16 (supersedes the earlier media organization report).
**Scope:** `assets/`, `media/` and every repository path that depends on them.
**Status:** Historical report; its evidence tree and placeholder structure are
superseded by the later owner-approved visual-only media policy and
placeholder cleanup.

> **Historical report note:** This records the asset/media organization pass
> that introduced `media/evidence/` and placeholder categories. The
> owner-approved cleanup retired `media/evidence/`, removed all empty
> placeholder directories and made `media/` visual-only. Current media rules
> and provenance are in [media/README.md](../../media/README.md) and
> [EVIDENCE-INDEX.md](EVIDENCE-INDEX.md).

## 1. Structure at the time of this pass (historical)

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
5. **Added real nonvisual evidence (later retired):** the candidate manifest
   and six-entry QEMU validation JSON, normal-entry serial log, host-test
   output and Python tooling test output were once tracked under
   `media/evidence/`. The owner-approved visual-only cleanup removed them from
   the working tree; they remain in Git history and the local validation
   record is at `build/testing/nova-os-uefi-candidate.validation.json`.
6. **Placeholder history:** two media placeholders were removed in this pass;
   all remaining placeholder directories under `media/` and the rest of the
   repository were removed by the later owner-approved placeholder cleanup.
7. **Added offline media validation:** `core/media.py` and `core/test_media.py`
   check image signatures, SVG safety and conceptual labels, alt text, image
   paths, duplicate media, visual-only policy, placeholder hygiene and index
   coverage. `nova verify` runs the check.
8. **Updated affected documentation:** root `README.md`, `PROJECT-STATUS.md`,
   `ROADMAP.md`, `CHANGELOG.md`, `documentation/README.md`,
   `documentation/reports/EVIDENCE-INDEX.md`, `documentation/development/ISO-ARTIFACT-MANAGEMENT.md`,
   `documentation/development/EVIDENCE-LABELS.md`,
   `documentation/testing/TESTING-STRATEGY.md`,
   `documentation/hardware/HARDWARE-VALIDATION-CHECKLIST.md`,
   `documentation/terminal/TERMINAL-IMPLEMENTATION.md`,
   `documentation/desktop/DESKTOP.md` and subsystem documents.
9. **No video added:** static screenshots and structured records showed the
   behavior; no short recording added essential evidence. The empty video
   placeholder folders were later removed.

## 3. Evidence classification and limits

- This 2026-12-17 report records the four screenshots then present, all
genuine QEMU/OVMF framebuffer captures from the clean candidate ISO built from
`1af5432` (23,191,552 bytes, SHA-256
`48e07d2617e620007a59ae850a08f57baad8a05791c6e732f7811f37c66b4d2a`). The
current evidence index records five screenshots and their exact provenance;
`EVIDENCE-INDEX.md` is authoritative. QEMU captures are not physical-hardware
evidence.
- The six conceptual diagrams are original NOVA vector artwork under CC BY 4.0.
  They explain implemented systems or limits and do not claim runtime proof.
- The complete logs, test outputs and six rendered log-excerpt PNGs were
  historical pre-final evidence, not current-candidate captures; they were
  retired from `media/` under the visual-only policy and remain in Git history.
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
- **Evidence:** do not store logs, test output or JSON records under `media/`.
  Routine diagnostics use terminal output or temporary system files; the one
  machine-readable validation record is
  `build/testing/nova-os-uefi-candidate.validation.json`, and historical
  evidence is in Git history/CI. Label QEMU media clearly as QEMU/OVMF, not
  physical hardware. Give every QEMU capture the source commit, candidate ISO
  size/SHA-256, entry, exact command and image hash.
- **Duplicates and names:** keep one canonical file and link it. Use lowercase
  kebab-case names with no spaces or version suffixes.
- **Licence:** NOVA-authored media is CC BY 4.0. Third-party media needs a
  recorded licence and notice; none is tracked today.
- **Indexes:** update `media/README.md` and `EVIDENCE-INDEX.md` in the same
  change as any media add, move or removal.

## 5. Validation and remaining limits

Validation for this historical pass is recorded in
[`CHANGELOG.md`](../../CHANGELOG.md): 112 Python tooling tests, `nova verify`,
internal links, badge checks, Markdown lint, 1,201 workspace tests and the
six-entry QEMU suite passed for the clean candidate built from `1af5432`.
Implementation commit `1e72a6b` later passed GitHub Actions run `49893573628`
with all six jobs successful.

Remaining limits:

- No desktop, settings, application or hardware screenshots exist because
  those features are not implemented or not physically tested.
- No video is tracked; empty video category folders were removed.
- Large recordings are not configured for Git LFS; add a storage policy only
  when a real recording exists.

[Back to top](#asset-and-media-organization-report)
