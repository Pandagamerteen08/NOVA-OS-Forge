# NOVA OS Evidence Index (2026-12-16)

**Status:** Current index of genuine local evidence for the Terminal
information-command, custom-badge, language-documentation and media pass.
**Scope:** QEMU/OVMF and Windows development-host output for the approved
uniprocessor reference scope. This is not physical-hardware evidence and not a
release-readiness claim. Evidence labels are defined in
[EVIDENCE-LABELS.md](../development/EVIDENCE-LABELS.md).

All images below are real output. The four files under `media/screenshots/` are
unedited QEMU framebuffer captures made with the QEMU monitor `screendump`
command. The six historical PNG files under `media/evidence/` are labeled,
verbatim transcriptions of earlier QEMU serial or host-test output with original
line numbers and source hashes in their footers; they are not UI screenshots,
mockups or reconstructed results. The new nonvisual evidence is stored as
complete text logs and JSON records instead of screenshots of text.

## Current candidate and validation record

- **Source commit:** `1af5432f6aa6b4a5372efe6d13533295a985ce08` (`source_dirty: false` at build start and end).
- **Candidate ISO:** `build/candidate/nova-os-uefi-candidate.iso`, 23,191,552 bytes, SHA-256 `48e07d2617e620007a59ae850a08f57baad8a05791c6e732f7811f37c66b4d2a`.
- **QEMU suite:** all six entries (`normal`, `exception`, `page_fault`, `block`, `driver`, `dma`) passed on 2026-12-16 against this ISO. The normal entry reported `[SEC] Security probe passed: 43 checks, 0 failed.` and exercised all ten Terminal commands, including `system`, `memory`, `processes` and `uptime`.
- **Candidate state:** unpromoted. The known-good ISO remains 18,962,432 bytes, SHA-256 `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad` (unchanged).
- **CI and live badges:** the pushed commit's GitHub Actions result is tracked by the [validation workflow](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/workflows/rust-check.yml) and the [custom NOVA validation badges](../../assets/badges/README.md); earlier baseline `226c515` passed run `49840335323`, which is historical and does not cover this candidate.

### Structured and text evidence

| File | What it records | Size (bytes) | SHA-256 |
| --- | --- | ---: | --- |
| [`media/evidence/validation/candidate-manifest-1af5432.json`](../../media/evidence/validation/candidate-manifest-1af5432.json) | Exact copy of the candidate manifest: clean source commit, ISO size/SHA-256, toolchain versions and four kernel entries. | 2,161 | `be4d954395e31f809b16e90dbff759598a290e74a54bdc303ebb31284c63e18e` |
| [`media/evidence/validation/qemu-six-entry-validation-1af5432.json`](../../media/evidence/validation/qemu-six-entry-validation-1af5432.json) | Verbatim consolidated boot-test result (LF line endings): matching ISO SHA-256/size/commit and all six tests `passed`. | 546 | `0f18d3d93c47abdeeece3b688c5d19c10821e60adaa884e00a8b5b2add41b76e` |
| [`media/evidence/logs/qemu-normal-serial-1af5432.log`](../../media/evidence/logs/qemu-normal-serial-1af5432.log) | Complete normal-entry serial log (LF line endings), including security probe, survival checks, Terminal commands and ten-command output. | 41,776 | `6262c8eef14f2e14453ce6d827b67867bb4817c31c6e7a77ef4a77a6d8a51950` |
| [`media/evidence/test-results/workspace-host-tests-1af5432.txt`](../../media/evidence/test-results/workspace-host-tests-1af5432.txt) | Verbatim `cargo test --workspace --exclude nova-kernel -j 1` output (trailing blank lines trimmed): 1,201 passed, 0 failed in 46 test-result suites. | 85,702 | `7571be37b1faacf9d421b9ce7465e0e760d87e3db33f5d69a769d94c590d757f` |
| [`media/evidence/test-results/python-tooling-tests-20261216.txt`](../../media/evidence/test-results/python-tooling-tests-20261216.txt) | Complete `python -m unittest discover -s core -p 'test_*.py'` output (LF line endings) for the final integrated tree: 94 tests passed, including badge, language-classification, media-integrity and repository-placeholder tests. | 319 | `0655423a07efcfc78b44cdf5ff1ba2ba9abc0ccc6eb5b6aa9faf974cd81cb494` |

## QEMU framebuffer captures

All four captures are 1024x768 framebuffer PNGs from the clean candidate ISO
above, captured with `core/capture_evidence.py` on the normal entry. They are
QEMU/OVMF evidence only, not physical-hardware proof.

| Image | What it shows | Capture and log | Image SHA-256 |
| --- | --- | --- | --- |
| [`boot-normal.png`](../../media/screenshots/boot/boot-normal.png) | NOVA OS boot screen: framebuffer ready, Limine, UEFI, x86-64, version 0.0.1 and "NOVA KERNEL IS ALIVE". | `python core/capture_evidence.py --entry normal --output media/screenshots/boot/boot-normal.png --serial-log build/reports/qemu/capture-normal-boot-1af5432.log`; 5,860 bytes; serial log SHA-256 `a4db4b4c80339d1a1a26be32154104b39bf4d0857862b7b028cf2445b04f81d1`. | `cc6c2f03888924705924430769622393fc0b4f4a06071945dc8821b4b9b40e2b` |
| [`terminal-qemu-ovmf.png`](../../media/screenshots/terminal/terminal-qemu-ovmf.png) | Native NOVA Terminal startup screen with Spleen 8x16 text, `nova>` prompt, vertical caret and ABI `0x0410`. | `python core/capture_evidence.py --entry normal --marker "[TERMINAL] Prompt ready." --settle 1.0 --output media/screenshots/terminal/terminal-qemu-ovmf.png --serial-log build/reports/qemu/capture-normal-terminal-startup-1af5432.log`; 5,157 bytes; serial log SHA-256 `26576d7b1875608e6efb2a1fcdcdf0b7600a2686555b0d6c9e33744df8189aca`. Replaces the stale ABI `0x040f` image previously stored under `boot/`. | `2e67052afe3ad2541acd705fdeaa43b365d59ee038b956c724c5d38575a1c09e` |
| [`terminal-help-qemu-ovmf.png`](../../media/screenshots/terminal/terminal-help-qemu-ovmf.png) | `help` output listing all ten registered commands with summaries and usage lines. | `python core/capture_evidence.py --entry normal --command help --after-marker "[TERMINAL] Help registry:" --output media/screenshots/terminal/terminal-help-qemu-ovmf.png --serial-log build/reports/qemu/capture-normal-terminal-help-1af5432.log`; 12,345 bytes; serial log SHA-256 `54be680d8153bee4627852323d5c12b4c7a013c425f5e3b5b93de3341ad1287d`. | `4e4b78bb4be57ad4f657ca2973029d410db4daba8aaf294c91bcb50ac94aef6e` |
| [`terminal-commands-qemu-ovmf.png`](../../media/screenshots/terminal/terminal-commands-qemu-ovmf.png) | Genuine output of `system`, `memory`, `processes` and `uptime`: kernel version, frame/heap totals, live PID 40 record and TSC-based uptime. | `python core/capture_evidence.py --entry normal --command system --command memory --command processes --command uptime --after-marker "[TERMINAL] Uptime displayed." --output media/screenshots/terminal/terminal-commands-qemu-ovmf.png --serial-log build/reports/qemu/capture-normal-terminal-commands-1af5432.log`; 10,951 bytes; serial log SHA-256 `2aa733eeae10f270fd0f08e4c8a3315ab68b6d1c1f38bd6fb060adbc5f06d700`. | `c99d02f9cac0f020ab47b7dec6fda27859f569a9288ccec36b2963866f55c312` |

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
| [`keyboard-ownership.svg`](../../media/diagrams/kernel/keyboard-ownership.svg) | i8042 IRQ1, bounded event queue, Ctrl+Alt+T detection, owner check and current blocking wait limitation. | `9d0da10aa972bf7f6910121e2bd58f65ea5a99a4381125fa40b65fa8b6d55eeb` |
| [`memory-info-flow.svg`](../../media/diagrams/memory/memory-info-flow.svg) | Frame allocator and locked heap totals flowing into the 104-byte `MemoryInfo` record with availability flags. | `e569ae8769f7ddd1198558bfe362b511ec591f6ee45ffd9ee71cb5880e63e3f5` |
| [`process-lifecycle.svg`](../../media/diagrams/processes/process-lifecycle.svg) | Process states, spawn/wait rules, orphan cleanup, ownership release and resource reclamation. | `6ccd4e95addd54cc2e2d737d43c9d124ef1a57f4ddb8dc7f311390c4f7cc8e02` |

## Historical labeled log-excerpt images

These six images remain labeled records of earlier 2026-12-15/16 interim
capture runs. They are historical evidence, not the current candidate run. The
QEMU serial excerpt source is `build/reports/qemu/boot-20261215-191255-normal.log`
(source SHA-256 `499db1dd55936f4c219b98a155fe489904e582c6126e88f2d851e54d26591ecd`);
the host-test excerpt source is `build/memory-tests.log` from
`cargo test -p nova-memory` (source SHA-256
`1dc6477bfc9a32de010ed06d92acbfccb30b0abb6309ed15405835cf54335030`).

| Image | What it shows | Image SHA-256 |
| --- | --- | --- |
| [`process-scheduling-log.png`](../../media/evidence/logs/process-scheduling-log.png) | Concurrent PIDs 14 and 15, DF=1 syscall test, timer preemptions, exit codes 24/25, frame reclamation and FPU/SSE isolation. | `30b4e27e0e3f5c781ce87ada22ed00a6be615caab27f92c99d3dbad7e75821a3` |
| [`fpu-sse-isolation-log.png`](../../media/evidence/logs/fpu-sse-isolation-log.png) | x87/SSE enable line and concurrent-test FPU isolation result. | `eab9f718c3afa16d8eb053f38631dcf6284f30a01865d42c73373d91d5250f76` |
| [`process-lifecycle-log.png`](../../media/evidence/logs/process-lifecycle-log.png) | Spawn/wait/yield counters, orphan cleanup and invalid saved-frame tests. | `b9cc583331924fa3b08441ee2cb4ac517fa90e746de08348a0beb836343da8ea` |
| [`syscall-validation-log.png`](../../media/evidence/logs/syscall-validation-log.png) | Unknown syscall rejection, ABI `0x40e` error count, preemption syscalls and concurrent exit codes. | `ab605eff8b7344150d6aeb1bb63ded31e0ab98c07c0410330b7f8999cad8daa6` |
| [`interrupt-keyboard-log.png`](../../media/evidence/logs/interrupt-keyboard-log.png) | APIC timer, IRQ routes, duplicate-vector claim regression and injected keyboard events. | `432b1fcfb9c6aa04f542e503d7f77186aa707ed6ab21688af289d4060c71e51e` |
| [`memory-failure-injection-tests.png`](../../media/evidence/test-results/memory-failure-injection-tests.png) | Selected passing allocator, page-zero, teardown and retry host tests. | `063f2d67688c17017a357a79ae8eed1c67b1c4997da71c6954405623dcb69299` |

No video is tracked; still screenshots, complete serial logs and structured test
results show the current behavior. Video placeholders remain under
`media/videos/` until a recording adds meaningful motion or interaction
evidence.

## Related records

- [media/README.md](../../media/README.md) — media layout, rules and inventory.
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
