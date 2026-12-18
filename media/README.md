# NOVA OS media

This directory holds visual media only: genuine screenshots, videos and
conceptual diagrams. Logs, test output, validation JSON, build reports and
other nonvisual records do not belong in `media/`; keep current validation
records in CI artifacts or build output outside this directory. Branding belongs
only in [`assets/branding/`](../assets/branding/README.md) and custom badge SVGs
belong only in [`assets/badges/`](../assets/badges/README.md). There is no
`media/branding/` directory.

## Layout

```text
media/
├── README.md
├── screenshots/
│   ├── boot/               genuine boot-screen captures
│   ├── session/            genuine neutral pre-desktop session captures
│   └── terminal/           genuine Terminal captures
└── diagrams/
    ├── architecture/       Terminal architecture and syscall boundary
    ├── graphics/           display ownership
    ├── kernel/             keyboard ownership and event flow
    ├── memory/             memory information flow
    └── processes/          process lifecycle and cleanup
```

Create a category such as `media/videos/` only when a real visual asset exists.
Do not keep empty placeholder directories or `.gitkeep` files. Do not put loose
files directly in `media/`. Keep one canonical copy of an image and link it
from every document that needs it.

## Naming and format conventions

- Use lowercase kebab-case names with no spaces or version suffixes.
- Put subsystem screenshots in `media/screenshots/<category>/`.
- Put conceptual diagrams in `media/diagrams/<subsystem>/` and label them
  conceptual in the image and its caption.
- Captured QEMU PNGs are 1024x768, 32-bit XRGB framebuffer captures made with
  the QEMU monitor `screendump` command. Keep them unedited.
- Videos are optional and no video is tracked. Create one only when motion or
  interaction adds visual value that screenshots cannot show. Keep a
  demonstration short (about 5-20 seconds), use a compressed format and keep it
  at or below 5 MB where practical, with 10 MB as the maximum.
- Do not store rendered log excerpts, serial logs, host-test transcripts or
  validation JSON in `media/`. Genuine test output and validation records belong
  in CI logs/artifacts, build output outside `media/`, or Git history.
- Do not fabricate screenshots, diagrams presented as screenshots, test output,
  log lines or hardware photographs. Do not edit test output to look successful.

## Provenance and current inventory

NOVA-authored visual media in this directory is licensed under CC BY 4.0.
Detailed capture commands, source hashes, validation provenance and historical
notes are in
[`documentation/reports/EVIDENCE-INDEX.md`](../documentation/reports/EVIDENCE-INDEX.md).

The three Terminal screenshots were captured from the historical clean
candidate ISO built from commit
`1af5432f6aa6b4a5372efe6d13533295a985ce08` (23,191,552 bytes, SHA-256
`48e07d2617e620007a59ae850a08f57baad8a05791c6e732f7811f37c66b4d2a`).
The neutral-session screenshot was captured on 2026-12-18 from the pre-desktop
provisional candidate with the PS/2 mouse, neutral session, software cursor and
explicit Terminal handoff. It is QEMU/OVMF evidence only. The
replaced `boot-normal.png` was captured during the 2026-12-17 stabilization
work from a provisional production candidate ISO built from a modified tree
(`source_dirty: true`, 10,100,736 bytes, SHA-256
`3015f823c05278ae2465bae20892f7f3a833b92223064a709159f62c69e60d12`), before the
final clean candidate (10,110,976 bytes, SHA-256
`c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`, source
commit `606de54701898a11af4f5f0883afc753a04b5429`, `source_dirty: false`) passed
all seven tests. The suite defines seven sequential tests; validation records
are kept outside `media/`. All QEMU evidence below is **QEMU/OVMF evidence
only**, not physical-hardware validation. The known-good ISO is unchanged at
18,962,432 bytes, SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad` under
`build/known good ISO/`; the testing candidate is under `build/testing/` and
has not been promoted or classified as a released production ISO.

### Screenshots

| Path | Kind | Provenance |
| --- | --- | --- |
| `screenshots/boot/boot-normal.png` | Genuine QEMU framebuffer capture, 8,028 bytes, SHA-256 `7f1ee39a86b94ce1372fcda98c43a450649bdd1724e35b89c7b5211c9b3107b0` | Single `NOVA OS` production entry after `[STARTUP] Startup READY received; completed state displayed.`; shows completed startup overlay, real no-device storage state, Display/Input Ready and Network/Audio Pending; `core/capture_evidence.py` and QEMU `screendump`; provisional stabilization candidate ISO SHA-256 `3015f823c05278ae2465bae20892f7f3a833b92223064a709159f62c69e60d12` (clean validation candidate: 10,110,976 bytes, SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04`, commit `606de54`). |
| `screenshots/session/neutral-session.png` | Genuine QEMU framebuffer capture, 7,583 bytes, SHA-256 `59a13b3a76c230ea490a2f3adbfd109cb8e49f48a7adc5e2a10cb21cfd3c3acb` | Normal production entry after `[SESSION] Neutral session ready`; shows the NOVA mark, live uptime, `Keyboard ready`, `Pointer ready`, shortcut help, `Terminal starts only on request.` and the software cursor on the neutral pre-desktop session with no Terminal or desktop shell. Captured with `python core/capture_evidence.py --marker "[SESSION] Neutral session ready" --output media/screenshots/session/neutral-session.png` from the 2026-12-18 pre-desktop provisional candidate (10,215,424 bytes, SHA-256 `b6f46ad647177b2295fb919dee26acd97eb91bf5fbd67bd09d01972e26052480`, `source_dirty: true`); the clean final candidate manifest and validation record under `build/testing/` are authoritative. QEMU/OVMF evidence only. |
| `screenshots/terminal/terminal-qemu-ovmf.png` | Genuine QEMU framebuffer capture, 5,157 bytes, SHA-256 `2e67052afe3ad2541acd705fdeaa43b365d59ee038b956c724c5d38575a1c09e` | Normal entry after `[TERMINAL] Prompt ready.`; shows the `nova>` prompt, vertical caret and ABI `0x0410`; the `1af5432` clean candidate ISO. |
| `screenshots/terminal/terminal-help-qemu-ovmf.png` | Genuine QEMU framebuffer capture, 12,345 bytes, SHA-256 `4e4b78bb4be57ad4f657ca2973029d410db4daba8aaf294c91bcb50ac94aef6e` | Normal entry after typing `help` through the QEMU monitor; shows all ten registered commands; the `1af5432` clean candidate ISO. |
| `screenshots/terminal/terminal-commands-qemu-ovmf.png` | Genuine QEMU framebuffer capture, 10,951 bytes, SHA-256 `c99d02f9cac0f020ab47b7dec6fda27859f569a9288ccec36b2963866f55c312` | Normal entry after typing `system`, `memory`, `processes` and `uptime`; shows real read-only output from ABI `0x0410`; the `1af5432` clean candidate ISO. |

### Conceptual diagrams

All six diagrams are original NOVA vector artwork, Copyright (C) 2026
Pandagamerteen08, licensed under CC BY 4.0. Each has a `<title>` and `<desc>`
that label it as a conceptual diagram, not a screenshot or runtime capture.

| Path | Subject | SHA-256 |
| --- | --- | --- |
| `diagrams/architecture/terminal-architecture.svg` | Ring-3 Terminal, renderer and kernel display/keyboard mechanisms | `d56af41ed96d0cfca2ed404fe5987d18ef6276c743c46e8e64208a66d988b7da` |
| `diagrams/architecture/terminal-syscall-boundary.svg` | ABI `0x0410` boundary and validation order | `1d2840585fd0e6a9550877ebe8758edc60df374b608c3cdbf3f75551c5e9fa7f` |
| `diagrams/graphics/display-ownership.svg` | Single-owner display surface and present path | `d5711b97cef00be9d52b4912f3bc082ca1fb60022a14c889725d68eac0a2fa90` |
| `diagrams/kernel/keyboard-ownership.svg` | Keyboard ownership, queue, shortcut, Blocked wait and resume revalidation path | `04985fc15e8a66e83f3e89db2b43650a5d2e3212a59643c920af2c6a1a54cded` |
| `diagrams/memory/memory-info-flow.svg` | Frame and heap data copied by `SYS_MEMORY_INFO` | `e569ae8769f7ddd1198558bfe362b511ec591f6ee45ffd9ee71cb5880e63e3f5` |
| `diagrams/processes/process-lifecycle.svg` | Process states, spawn/wait, waiting-descendant cleanup and reclamation | `3119a3229f1ac9a928b8eecbe6c5e8e72dc89ad590f233b007b1b798d80109e4` |

No third-party media is tracked. No video is tracked; the current updates are
shown by screenshots and diagrams. Earlier tracked logs and rendered excerpts
under this directory were removed under the visual-only media policy; their
history remains in Git and related documents keep text summaries.

## Rules for adding media

- Label every QEMU image as **QEMU/OVMF evidence**, never physical hardware.
- Record the source commit, candidate ISO size and SHA-256, entry, exact capture
  command and image SHA-256 in `EVIDENCE-INDEX.md`.
- Record conceptual diagrams with author, licence and source, and label them
  conceptual in the image and caption.
- Give every Markdown image meaningful alt text and a caption that says what it
  shows and what it proves.
- Update this file and `documentation/reports/EVIDENCE-INDEX.md` in the same
  change that adds, moves or removes a media asset.
- Do not commit `build/` logs, temporary capture files or nonvisual evidence to
  `media/`.
- Do not add empty placeholder directories or `.gitkeep` files under `media/`;
  create a category with its first real visual asset.

[Back to top](#nova-os-media)
