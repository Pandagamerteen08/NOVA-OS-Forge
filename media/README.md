# NOVA OS media

This directory holds project screenshots, videos, diagrams and evidence.
Branding belongs only in [`assets/branding/`](../assets/branding/README.md) and
custom badge SVGs belong only in [`assets/badges/`](../assets/badges/README.md).
There is no `media/branding/` directory.

## Layout

```text
media/
├── screenshots/
│   ├── boot/               boot sequence screenshots
│   ├── terminal/           Terminal screenshots
│   ├── desktop/            empty placeholder (desktop is not implemented)
│   ├── applications/       empty placeholder (no user applications yet)
│   ├── settings/           empty placeholder (no settings application yet)
│   └── hardware/           empty placeholder (no physical-hardware run yet)
├── videos/                 empty category placeholders; no video is tracked
├── diagrams/               conceptual diagrams by subsystem
│   ├── architecture/       Terminal architecture and syscall boundary
│   ├── graphics/           display ownership
│   ├── kernel/             keyboard ownership and event flow
│   ├── memory/             memory information flow
│   ├── processes/          process lifecycle and cleanup
│   ├── boot/               empty placeholder
│   ├── storage/            empty placeholder
│   └── networking/         empty placeholder
└── evidence/
    ├── logs/               QEMU serial logs and labeled historical excerpts
    ├── test-results/       host-test output and labeled historical excerpts
    └── validation/         machine-readable candidate and QEMU validation records
```

Empty categories keep one `.gitkeep` placeholder. A directory with meaningful
tracked content has no `.gitkeep`. Do not put loose files directly in `media/`.
Keep one canonical copy of an image and link it from every document that needs
it.

## Naming and format conventions

- Use lowercase kebab-case names with no spaces or version suffixes.
- Put subsystem screenshots in `media/screenshots/<category>/`.
- Put conceptual diagrams in `media/diagrams/<subsystem>/` and label them
  conceptual in the image and its caption.
- Put rendered log excerpts and serial logs in `media/evidence/logs/`, test
  output in `media/evidence/test-results/`, and structured validation records
  in `media/evidence/validation/`.
- Prefer text logs and JSON records over screenshots of text.
- Captured QEMU PNGs are 1024x768, 32-bit XRGB framebuffer captures made with
  the QEMU monitor `screendump` command. Keep them unedited.
- Videos are optional and no video is tracked. Create one only when motion or
  interaction adds evidence that screenshots and logs cannot show. Keep a
  demonstration short (about 5-20 seconds), use a compressed format and keep it
  at or below 5 MB where practical, with 10 MB as the maximum.
- Do not fabricate screenshots, diagrams presented as screenshots, test output,
  log lines or hardware photographs. Do not edit test output to look
  successful.

## Provenance and current inventory

NOVA-authored media in this directory is licensed under CC BY 4.0. Detailed
capture commands, source hashes, validation records and historical-excerpt
notes are in
[`documentation/reports/EVIDENCE-INDEX.md`](../documentation/reports/EVIDENCE-INDEX.md).

Current candidate for the tracked evidence: commit
`1af5432f6aa6b4a5372efe6d13533295a985ce08`, clean candidate ISO
`build/candidate/nova-os-uefi-candidate.iso` (23,191,552 bytes, SHA-256
`48e07d2617e620007a59ae850a08f57baad8a05791c6e732f7811f37c66b4d2a`). All
QEMU evidence below is **QEMU/OVMF evidence only**, not physical-hardware
validation. The known-good ISO is unchanged at 18,962,432 bytes, SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`; the
candidate has not been promoted.

### Screenshots

| Path | Kind | Provenance |
| --- | --- | --- |
| `screenshots/boot/boot-normal.png` | Genuine QEMU framebuffer capture, 5,860 bytes, SHA-256 `cc6c2f03888924705924430769622393fc0b4f4a06071945dc8821b4b9b40e2b` | Normal Limine entry after `[GRAPHICS] NOVA screen rendered.`; `core/capture_evidence.py` and QEMU `screendump`; clean candidate ISO above. |
| `screenshots/terminal/terminal-qemu-ovmf.png` | Genuine QEMU framebuffer capture, 5,157 bytes, SHA-256 `2e67052afe3ad2541acd705fdeaa43b365d59ee038b956c724c5d38575a1c09e` | Normal entry after `[TERMINAL] Prompt ready.`; shows the `nova>` prompt, vertical caret and ABI `0x0410`; clean candidate ISO above. Replaces the stale ABI `0x040f` capture that was previously under `screenshots/boot/`. |
| `screenshots/terminal/terminal-help-qemu-ovmf.png` | Genuine QEMU framebuffer capture, 12,345 bytes, SHA-256 `4e4b78bb4be57ad4f657ca2973029d410db4daba8aaf294c91bcb50ac94aef6e` | Normal entry after typing `help` through the QEMU monitor; shows all ten registered commands; clean candidate ISO above. |
| `screenshots/terminal/terminal-commands-qemu-ovmf.png` | Genuine QEMU framebuffer capture, 10,951 bytes, SHA-256 `c99d02f9cac0f020ab47b7dec6fda27859f569a9288ccec36b2963866f55c312` | Normal entry after typing `system`, `memory`, `processes` and `uptime`; shows real read-only output from ABI `0x0410`; clean candidate ISO above. |

### Conceptual diagrams

All six diagrams are original NOVA vector artwork, Copyright (C) 2026
Pandagamerteen08, licensed under CC BY 4.0. Each has a `<title>` and `<desc>`
that label it as a conceptual diagram, not a screenshot or runtime capture.

| Path | Subject | SHA-256 |
| --- | --- | --- |
| `diagrams/architecture/terminal-architecture.svg` | Ring-3 Terminal, renderer and kernel display/keyboard mechanisms | `d56af41ed96d0cfca2ed404fe5987d18ef6276c743c46e8e64208a66d988b7da` |
| `diagrams/architecture/terminal-syscall-boundary.svg` | ABI `0x0410` boundary and validation order | `1d2840585fd0e6a9550877ebe8758edc60df374b608c3cdbf3f75551c5e9fa7f` |
| `diagrams/graphics/display-ownership.svg` | Single-owner display surface and present path | `d5711b97cef00be9d52b4912f3bc082ca1fb60022a14c889725d68eac0a2fa90` |
| `diagrams/kernel/keyboard-ownership.svg` | Keyboard ownership, queue, shortcut and wait path | `9d0da10aa972bf7f6910121e2bd58f65ea5a99a4381125fa40b65fa8b6d55eeb` |
| `diagrams/memory/memory-info-flow.svg` | Frame and heap data copied by `SYS_MEMORY_INFO` | `e569ae8769f7ddd1198558bfe362b511ec591f6ee45ffd9ee71cb5880e63e3f5` |
| `diagrams/processes/process-lifecycle.svg` | Process states, spawn/wait, cleanup and reclamation | `6ccd4e95addd54cc2e2d737d43c9d124ef1a57f4ddb8dc7f311390c4f7cc8e02` |

### Evidence

| Path | Kind | Provenance |
| --- | --- | --- |
| `evidence/validation/candidate-manifest-1af5432.json` | Machine-readable candidate manifest, 2,161 bytes, SHA-256 `be4d954395e31f809b16e90dbff759598a290e74a54bdc303ebb31284c63e18e` | Exact copy of `build/candidate/nova-os-uefi-candidate.json` for clean commit `1af5432`; records source commit, `source_dirty: false`, ISO size/SHA-256 and kernel entries. |
| `evidence/validation/qemu-six-entry-validation-1af5432.json` | Machine-readable QEMU suite result, 546 bytes, SHA-256 `0f18d3d93c47abdeeece3b688c5d19c10821e60adaa884e00a8b5b2add41b76e` | Verbatim copy (LF line endings) of `build/reports/qemu/consolidated-validation.json`; all six entries `passed` for candidate ISO SHA-256 above. |
| `evidence/logs/qemu-normal-serial-1af5432.log` | Complete normal-entry QEMU serial log, 41,776 bytes, SHA-256 `6262c8eef14f2e14453ce6d827b67867bb4817c31c6e7a77ef4a77a6d8a51950` | Verbatim copy (LF line endings) of `build/reports/qemu/boot-20261216-134219-normal.log`; includes security probe 43 checks, ten-command Terminal sequence and read-only information output. |
| `evidence/test-results/workspace-host-tests-1af5432.txt` | Host test output, 85,702 bytes, SHA-256 `7571be37b1faacf9d421b9ce7465e0e760d87e3db33f5d69a769d94c590d757f` | Verbatim output of `cargo test --workspace --exclude nova-kernel -j 1` on the Windows development host: 1,201 passed, 0 failed in 46 test-result suites; trailing blank lines trimmed. |
| `evidence/test-results/python-tooling-tests-20261216.txt` | Python tooling test output, 636 bytes, SHA-256 `5a068e02d8a65b91eb4d9fc895388d1e12dec64e509b86f98b36331e2990ff59` | Verbatim output (LF line endings) of `python -m unittest discover -s core -p 'test_*.py'` on the Windows host: 112 tests passed on the final integrated tree. |
| `evidence/logs/process-scheduling-log.png` | Historical rendered QEMU serial excerpt, 94,346 bytes | 2026-12-15/16 interim normal-entry run; not a screenshot. |
| `evidence/logs/fpu-sse-isolation-log.png` | Historical rendered QEMU serial excerpt, 85,698 bytes | Same interim run; not a screenshot. |
| `evidence/logs/process-lifecycle-log.png` | Historical rendered QEMU serial excerpt, 132,067 bytes | Same interim run; not a screenshot. |
| `evidence/logs/syscall-validation-log.png` | Historical rendered QEMU serial excerpt, 114,796 bytes | Same interim run; not a screenshot. |
| `evidence/logs/interrupt-keyboard-log.png` | Historical rendered QEMU serial excerpt, 197,876 bytes | Same interim run; not a screenshot. |
| `evidence/test-results/memory-failure-injection-tests.png` | Historical rendered host-test excerpt, 116,848 bytes | `cargo test -p nova-memory` on the Windows host; not a screenshot. |

No third-party media is tracked. No video is tracked because the current
updates are fully shown by screenshots, logs and structured evidence; the video
category placeholders remain until a recording adds real value.

## Rules for adding media

- Label every QEMU image as **QEMU/OVMF evidence**, never physical hardware.
- Record the source commit, candidate ISO size and SHA-256, entry, exact capture
  command, capture log and image SHA-256 in `EVIDENCE-INDEX.md`.
- Record conceptual diagrams with author, licence and source, and label them
  conceptual in the image and caption.
- Give every Markdown image meaningful alt text and a caption that says what it
  shows and what it proves.
- Update this file and `documentation/reports/EVIDENCE-INDEX.md` in the same
  change that adds, moves or removes a media asset.
- Remove a `.gitkeep` placeholder when a directory gains tracked content.
- Do not commit `build/` logs, temporary capture files or local machine paths
  outside a clearly labeled evidence record.

[Back to top](#nova-os-media)
