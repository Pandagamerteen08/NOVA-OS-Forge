# NOVA OS Evidence Index (2026-12-16)

**Status:** Current index of genuine visual evidence for the scheduler
blocking/sleeping milestone, Terminal information-command, custom-badge,
language-documentation and media pass.
**Scope:** QEMU/OVMF visual evidence and the recorded validation provenance for
the approved uniprocessor reference scope. This is not physical-hardware
evidence and not a release-readiness claim. Evidence labels are defined in
[EVIDENCE-LABELS.md](../development/EVIDENCE-LABELS.md).

`media/` is visual-only. It contains genuine QEMU framebuffer screenshots and
conceptual SVG diagrams. Logs, host-test output, machine-readable validation
records and rendered log excerpts are not tracked in `media/`; current
validation records belong in CI artifacts or build output outside `media/`, and
earlier tracked copies remain available in Git history. The four files under
`media/screenshots/` are unedited QEMU framebuffer captures made with the QEMU
monitor `screendump` command.

## Current candidate and validation provenance

- **Tracked screenshot source commit:** `1af5432f6aa6b4a5372efe6d13533295a985ce08` (`source_dirty: false` at build start and end). The four framebuffer captures below were taken from that clean candidate ISO.
- **Current candidate ISO:** `build/candidate/nova-os-uefi-candidate.iso`, 23,678,976 bytes, SHA-256 `f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`, built from clean commit `2080ca0e45302996b35405928d58b90e018296da` (`source_dirty: false`).
- **QEMU suite:** all six entries (`normal`, `exception`, `page_fault`, `block`, `driver`, `dma`) passed on 2026-12-16 against this candidate ISO. The normal entry reported `[SEC] Security probe passed: 43 checks, 0 failed.`, exercised all ten Terminal commands and verified the scheduler blocking, sleep, idle and blocked/sleeping descendant cleanup tests.
- **Candidate state:** unpromoted. The known-good ISO remains 18,962,432 bytes, SHA-256 `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad` (unchanged). The previous candidate backup is `2b9697fb958a7b2b4aaaffadd416757d77b01b5a060f4b199112f2cb864f1478` (23,678,976 bytes).
- **CI and live badges:** implementation commit `1e72a6b3ad258b57d6fd98bedd7813b558563260` passed GitHub Actions run `49893573628` (all six jobs succeeded); later commits have their own tracked runs. The latest results are tracked by the [validation workflow](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml) and the [custom NOVA validation badges](../../assets/badges/README.md). Earlier baseline `226c515` run `49840335323` is historical and does not cover this candidate.

Machine-readable validation JSON is produced as a build/CI artifact outside
`media/` (including the candidate validation record used for promotion).
Earlier tracked serial logs, host-test transcripts and rendered log excerpts
were removed from `media/` under the visual-only policy; their history remains
in Git.

## QEMU framebuffer captures

All four captures are 1024x768 framebuffer PNGs from the `1af5432` clean
candidate ISO, captured with `core/capture_evidence.py` on the normal entry. They are
QEMU/OVMF evidence only, not physical-hardware proof. Capture serial
diagnostics default to a temporary file that is cleaned after the run; pass
`--serial-log PATH` only for deliberate evidence capture.

| Image | What it shows | Capture | Image SHA-256 |
| --- | --- | --- | --- |
| [`boot-normal.png`](../../media/screenshots/boot/boot-normal.png) | NOVA OS boot screen: framebuffer ready, Limine, UEFI, x86-64, version 0.0.1 and "NOVA KERNEL IS ALIVE". | `python core/capture_evidence.py --entry normal --output media/screenshots/boot/boot-normal.png`; 5,860 bytes. | `cc6c2f03888924705924430769622393fc0b4f4a06071945dc8821b4b9b40e2b` |
| [`terminal-qemu-ovmf.png`](../../media/screenshots/terminal/terminal-qemu-ovmf.png) | Native NOVA Terminal startup screen with Spleen 8x16 text, `nova>` prompt, vertical caret and ABI `0x0410`. | `python core/capture_evidence.py --entry normal --marker "[TERMINAL] Prompt ready." --settle 1.0 --output media/screenshots/terminal/terminal-qemu-ovmf.png`; 5,157 bytes. | `2e67052afe3ad2541acd705fdeaa43b365d59ee038b956c724c5d38575a1c09e` |
| [`terminal-help-qemu-ovmf.png`](../../media/screenshots/terminal/terminal-help-qemu-ovmf.png) | `help` output listing all ten registered commands with summaries and usage lines. | `python core/capture_evidence.py --entry normal --command help --after-marker "[TERMINAL] Help registry:" --output media/screenshots/terminal/terminal-help-qemu-ovmf.png`; 12,345 bytes. | `4e4b78bb4be57ad4f657ca2973029d410db4daba8aaf294c91bcb50ac94aef6e` |
| [`terminal-commands-qemu-ovmf.png`](../../media/screenshots/terminal/terminal-commands-qemu-ovmf.png) | Genuine output of `system`, `memory`, `processes` and `uptime`: kernel version, frame/heap totals, live PID 40 record and TSC-based uptime. | `python core/capture_evidence.py --entry normal --command system --command memory --command processes --command uptime --after-marker "[TERMINAL] Uptime displayed." --output media/screenshots/terminal/terminal-commands-qemu-ovmf.png`; 10,951 bytes. | `c99d02f9cac0f020ab47b7dec6fda27859f569a9288ccec36b2963866f55c312` |

## Conceptual diagrams

All six files are original NOVA vector artwork, Copyright (C) 2026
Pandagamerteen08, licensed under CC BY 4.0. Each has `<title>` and `<desc>`
metadata labeling it as a conceptual diagram and explicitly says it is not a
screenshot or runtime capture.

| Diagram | Purpose | SHA-256 |
| --- | --- | --- |
| [`terminal-architecture.svg`](../../media/diagrams/architecture/terminal-architecture.svg) | Native ring-3 Terminal, 128x48 text grid, dirty-band renderer, display service and keyboard path. | `d56af41ed96d0cfca2ed404fe5987d18ef6276c743c46e8e64208a66d988b7da` |
| [`terminal-syscall-boundary.svg`](../../media/diagrams/architecture/terminal-syscall-boundary.svg) | ABI `0x0410` syscall boundary: calls 0-12 plus read-only calls 13-16 and validation order. | `1d2840585fd0e6a9550877ebe8758edc60df374b608c3cdbf3f75551c5e9fa7f` |
| [`display-ownership.svg`](../../media/diagrams/graphics/display-ownership.svg) | Single-owner display surface grant, bounded present and denial of another PID. | `d5711b97cef00be9d52b4912f3bc082ca1fb60022a14c889725d68eac0a2fa90` |
| [`keyboard-ownership.svg`](../../media/diagrams/kernel/keyboard-ownership.svg) | i8042 IRQ1, bounded event queue, Ctrl+Alt+T detection, owner check, Blocked keyboard wait and resume-time revalidation. | `04985fc15e8a66e83f3e89db2b43650a5d2e3212a59643c920af2c6a1a54cded` |
| [`memory-info-flow.svg`](../../media/diagrams/memory/memory-info-flow.svg) | Frame allocator and locked heap totals flowing into the 104-byte `MemoryInfo` record with availability flags. | `e569ae8769f7ddd1198558bfe362b511ec591f6ee45ffd9ee71cb5880e63e3f5` |
| [`process-lifecycle.svg`](../../media/diagrams/processes/process-lifecycle.svg) | Process states including Blocked/Sleeping waits, spawn/wait rules, orphaning and waiting-descendant cleanup, ownership release and resource reclamation. | `3119a3229f1ac9a928b8eecbe6c5e8e72dc89ad590f233b007b1b798d80109e4` |

No video is tracked; still screenshots and diagrams show the current visual
evidence. Do not add an empty video category placeholder; create
`media/videos/` only when a recording adds meaningful motion or interaction
evidence.

## Related records

- [media/README.md](../../media/README.md) — visual media layout, rules and inventory.
- [KERNEL-COMPLETION-REPORT.md](KERNEL-COMPLETION-REPORT.md) — classification
  and evidence summary for the kernel foundation.
- [KERNEL-ARCHITECTURE-SCOPE.md](KERNEL-ARCHITECTURE-SCOPE.md) — approved
  uniprocessor reference scope and deferred features.
- [HARDWARE-VALIDATION-CHECKLIST.md](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
  — physical tests, all **NOT RUN**.
- [EVIDENCE-LABELS.md](../development/EVIDENCE-LABELS.md) — evidence label
  rules.
- [TERMINAL-IMPLEMENTATION.md](../terminal/TERMINAL-IMPLEMENTATION.md) —
  Terminal commands, ABI `0x0410` and screenshot integration.

[Back to top](#nova-os-evidence-index-2026-12-16)
