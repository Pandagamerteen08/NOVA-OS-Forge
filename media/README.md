# NOVA OS media

This directory holds project screenshots, videos, diagrams and visual evidence.
Branding belongs only in [`assets/branding/`](../assets/branding/README.md);
there is no `media/branding/` directory.

## Layout

```text
media/
├── screenshots/
│   ├── boot/               boot sequence screenshots
│   ├── terminal/           terminal screenshots
│   ├── desktop/            desktop and shell screenshots
│   ├── applications/       application screenshots
│   ├── settings/           settings screenshots
│   └── hardware/           hardware-information screenshots
├── videos/
│   ├── boot/               boot recordings
│   ├── terminal/           terminal recordings
│   ├── desktop/            desktop recordings
│   ├── demonstrations/     short feature demonstrations
│   └── development/        development recordings and evidence
├── diagrams/               conceptual diagrams by subsystem
│   ├── architecture/       system architecture
│   ├── boot/               boot flow
│   ├── kernel/             kernel structure
│   ├── memory/             memory and paging
│   ├── processes/          process lifecycle and scheduling
│   ├── storage/            storage and filesystems
│   ├── graphics/           display and graphics
│   └── networking/         networking
└── evidence/
    ├── logs/               rendered verbatim log excerpts
    ├── test-results/       rendered host-test and QEMU result excerpts
    └── validation/         validation evidence records
```

Empty categories keep a `.gitkeep` placeholder until they have tracked content.
Do not put loose screenshots or videos directly in `media/`. Do not duplicate an
existing image; keep one canonical copy and link it.

## Evidence rules

- A QEMU framebuffer capture must be a real `screendump` PNG from the test ISO.
  State the ISO SHA-256, source commit and entry; label it as QEMU/OVMF
  evidence, not physical-hardware evidence.
- A log-excerpt image is a labeled verbatim transcription of saved serial or
  host-test output, with source path, line references and source hash. It is not
  a display screenshot. Store it under `media/evidence/`.
- A conceptual diagram must be labeled conceptual and record its author,
  licence and source. Store it under `media/diagrams/<subsystem>/`.
- Do not fabricate screenshots, test output or hardware photographs.
- Never record a QEMU run, log line or hash that was not observed.

## Provenance and licence

NOVA-authored media in this directory is licensed under CC BY 4.0. Detailed
source information and image SHA-256 values are in
[`documentation/reports/EVIDENCE-INDEX.md`](../documentation/reports/EVIDENCE-INDEX.md).

| Path | Kind | Provenance |
| --- | --- | --- |
| `screenshots/boot/boot-normal.png` | Genuine QEMU framebuffer capture | 1024x768 normal-entry boot screen captured with `core/capture_evidence.py` from the final candidate ISO built from `6bc1900` (SHA-256 `b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`). QEMU/OVMF evidence only, not physical hardware. |
| `evidence/logs/process-scheduling-log.png` | Rendered verbatim QEMU serial excerpt | Normal-entry serial log from the 2026-12-15/16 interim worktree run; QEMU/OVMF evidence only. |
| `evidence/logs/fpu-sse-isolation-log.png` | Rendered verbatim QEMU serial excerpt | Same interim normal-entry serial log; QEMU/OVMF evidence only. |
| `evidence/logs/process-lifecycle-log.png` | Rendered verbatim QEMU serial excerpt | Same interim normal-entry serial log; QEMU/OVMF evidence only. |
| `evidence/logs/syscall-validation-log.png` | Rendered verbatim QEMU serial excerpt | Same interim normal-entry serial log; QEMU/OVMF evidence only. |
| `evidence/logs/interrupt-keyboard-log.png` | Rendered verbatim QEMU serial excerpt | Same interim normal-entry serial log; QEMU/OVMF evidence only. |
| `evidence/test-results/memory-failure-injection-tests.png` | Rendered verbatim host-test excerpt | `cargo test -p nova-memory` output from the Windows development host. |

No third-party media is stored in this directory. No conceptual diagrams or
videos exist yet; the category directories are placeholders.

[Back to top](#nova-os-media)
