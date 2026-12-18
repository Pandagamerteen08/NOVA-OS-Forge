# NOVA OS Evidence Index (2026-12-18)

**Status:** Current index of genuine visual evidence after the 2026-12-18
pre-desktop input/session update (PS/2 mouse, software cursor, neutral session,
explicit Ctrl+Alt+T Terminal launch and Ctrl+Alt+Q close/return). Historical
candidate and CI values remain labeled as history. The clean final candidate
manifest, checksum and validation record under `build/testing/` are authoritative
for the latest rebuild.
**Scope:** QEMU/OVMF visual evidence and the recorded validation provenance for
the approved uniprocessor reference scope. This is not physical-hardware
evidence and not a release-readiness claim. Evidence labels are defined in
[EVIDENCE-LABELS.md](../development/EVIDENCE-LABELS.md).

`media/` is visual-only. It contains genuine QEMU framebuffer screenshots and
conceptual SVG diagrams. Logs, host-test output, machine-readable validation
records and rendered log excerpts are not tracked in `media/`; current
validation records belong in CI artifacts or build output outside `media/`, and
earlier tracked copies remain available in Git history. The five files under
`media/screenshots/` are unedited QEMU framebuffer captures made with the QEMU
monitor `screendump` command.

## Current candidate and validation provenance

- **Screenshot provenance:** `boot-normal.png` was captured during the 2026-12-17 stabilization work from a provisional production candidate ISO built from a modified working tree (`source_dirty: true`, 10,100,736 bytes, SHA-256 `3015f823c05278ae2465bae20892f7f3a833b92223064a709159f62c69e60d12`), before the final clean build. The neutral-session screenshot was captured on 2026-12-18 from the provisional pre-desktop candidate (`source_dirty: true`, 10,215,424 bytes, SHA-256 `b6f46ad647177b2295fb919dee26acd97eb91bf5fbd67bd09d01972e26052480`) after `[SESSION] Neutral session ready`. The three Terminal screenshots were captured from the historical clean candidate ISO built from `1af5432f6aa6b4a5372efe6d13533295a985ce08` (`source_dirty: false` at build time).
- **Testing candidate ISO (migration baseline):** at migration, `build/testing/nova-os-uefi-candidate.iso` was the testing artifact built from clean source commit `606de54701898a11af4f5f0883afc753a04b5429` (`source_dirty: false`, 10,110,976 bytes, SHA-256 `c1c4d839deebbcb70e82a45326402b62bdc760fa72d76176d48087dd24f2bd04` at migration). After any later clean rebuild, the manifest, checksum and validation record beside the ISO are authoritative; exact metadata is in `build/testing/nova-os-uefi-candidate.json` and `.iso.sha256`, and its validation record is `build/testing/nova-os-uefi-candidate.validation.json`. It passed all seven tests and remains **unpromoted**. `build/production/` currently has no approved production release; both known-good ISOs are preserved under `build/known good ISO/`. The historical clean candidate from `2080ca0` (23,678,976 bytes, SHA-256 `f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`) remains a record of that earlier six-entry pass.
- **QEMU suite:** the 2026-12-17 clean candidate passed all seven sequential tests (`normal`, `storage_probe`, `exception`, `page_fault`, `block`, `driver`, `dma`); that normal run predates the neutral session and expected automatic Terminal. On 2026-12-18 the local normal boot test passed against the pre-desktop provisional candidate with the neutral session, no automatic Terminal, seven-plus ordered PS/2 pointer events (movement, left/right buttons, wheel), Ctrl+Alt+T explicit Terminal launch, all Terminal checks, Ctrl+Alt+Q close and a second neutral session. The final clean rebuild's complete seven-test validation record is `build/testing/nova-os-uefi-candidate.validation.json`. Normal, driver and DMA boot the production ISO; the other four build isolated temporary single-entry diagnostic images outside the repository (storage_probe and block use disposable disks).
- **Candidate state:** unpromoted testing artifact. Both known-good ISOs under `build/known good ISO/` are unchanged: `nova-os-uefi-working.iso` 18,962,432 bytes, SHA-256 `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`; `nova-os-uefi-previous.iso` 4,675,584 bytes, SHA-256 `bdb2fd46f7f468b8a52fd4fbd27773bec55e219dc861f619e9712f2535bbf676`.
- **CI and live badges:** implementation commit `1e72a6b3ad258b57d6fd98bedd7813b558563260` passed GitHub Actions run `49893573628` (all six jobs succeeded); later commits have their own tracked runs. CI for the pushed stabilization commits is tracked in the [validation workflow](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml) and the [custom NOVA validation badges](../../assets/badges/README.md); check the run for the exact commit SHA. Earlier baseline `226c515` run `49840335323` is historical.

Machine-readable validation JSON is produced as a build/CI artifact outside
`media/` (including the candidate validation record used for promotion).
Earlier tracked serial logs, host-test transcripts and rendered log excerpts
were removed from `media/` under the visual-only policy; their history remains
in Git.

## QEMU framebuffer captures

All five captures are unedited 1024x768 QEMU framebuffer PNGs made with
`core/capture_evidence.py` and the QEMU monitor `screendump` command. The three
Terminal captures are from the `1af5432` clean candidate ISO; `boot-normal.png`
is from the 2026-12-17 stabilization provisional candidate, and
`session/neutral-session.png` is from the 2026-12-18 pre-desktop provisional
candidate, before the final clean build. They are QEMU/OVMF evidence only, not
physical-hardware proof. The capture helper uses the single
auto-boot production entry (no menu input) and a temporary serial log that is
cleaned after the run; pass `--serial-log PATH` only for deliberate evidence
capture.

| Image | What it shows | Capture | Image SHA-256 |
| --- | --- | --- | --- |
| [`boot-normal.png`](../../media/screenshots/boot/boot-normal.png) | Completed NOVA OS startup overlay: `Startup complete`, `Mode: Normal`, Storage Ready (`No storage device detected`), Display Ready (`Startup surface granted`), Input Ready (`PS/2 keyboard service`), Network/Audio Pending (`Not configured`), full green bar, `All required services ready.` and `Pre-desktop startup`. | `python core/capture_evidence.py --iso build/testing/nova-os-uefi-candidate.iso --marker "[STARTUP] Startup READY received; completed state displayed." --settle 0.1 --output D:/nova-boot-startup.png` (then copied to `media/screenshots/boot/boot-normal.png`); 8,028 bytes; captured during stabilization from the provisional candidate. | `7f1ee39a86b94ce1372fcda98c43a450649bdd1724e35b89c7b5211c9b3107b0` |
| [`session/neutral-session.png`](../../media/screenshots/session/neutral-session.png) | Neutral pre-desktop session: NOVA mark, live uptime, `Keyboard ready`, `Pointer ready`, shortcut help, `Terminal starts only on request.` and the software pointer cursor; no Terminal, taskbar, dock, launcher, panel or desktop shell. | `python core/capture_evidence.py --marker "[SESSION] Neutral session ready" --output media/screenshots/session/neutral-session.png`; 7,583 bytes; captured from the 2026-12-18 provisional pre-desktop candidate. | `59a13b3a76c230ea490a2f3adbfd109cb8e49f48a7adc5e2a10cb21cfd3c3acb` |
| [`terminal-qemu-ovmf.png`](../../media/screenshots/terminal/terminal-qemu-ovmf.png) | Native NOVA Terminal screen with Spleen 8x16 text, `nova>` prompt, vertical caret and ABI `0x0410` (shown after explicit Ctrl+Alt+T launch). | `python core/capture_evidence.py --entry normal --marker "[TERMINAL] Prompt ready." --settle 1.0 --output media/screenshots/terminal/terminal-qemu-ovmf.png`; 5,157 bytes. | `2e67052afe3ad2541acd705fdeaa43b365d59ee038b956c724c5d38575a1c09e` |
| [`terminal-help-qemu-ovmf.png`](../../media/screenshots/terminal/terminal-help-qemu-ovmf.png) | `help` output listing all ten registered commands with summaries and usage lines. | `python core/capture_evidence.py --entry normal --command help --after-marker "[TERMINAL] Help registry:" --output media/screenshots/terminal/terminal-help-qemu-ovmf.png`; 12,345 bytes. | `4e4b78bb4be57ad4f657ca2973029d410db4daba8aaf294c91bcb50ac94aef6e` |
| [`terminal-commands-qemu-ovmf.png`](../../media/screenshots/terminal/terminal-commands-qemu-ovmf.png) | Genuine output of `system`, `memory`, `processes` and `uptime`: kernel version, frame/heap totals, live PID 40 record and TSC-based uptime. | `python core/capture_evidence.py --entry normal --command system --command memory --command processes --command uptime --after-marker "[TERMINAL] Uptime displayed." --output media/screenshots/terminal/terminal-commands-qemu-ovmf.png`; 10,951 bytes. | `c99d02f9cac0f020ab47b7dec6fda27859f569a9288ccec36b2963866f55c312` |

Historical note: the earlier `boot-normal.png` early-boot capture (5,860 bytes,
SHA-256 `cc6c2f03888924705924430769622393fc0b4f4a06071945dc8821b4b9b40e2b`)
was replaced by the completed startup overlay capture above; its history remains
in Git.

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

[Back to top](#nova-os-evidence-index-2026-12-18)
