# NOVA OS Evidence Index (2026-12-16)

**Status:** Current index of genuine local evidence images. Provenance and
media rules are also summarized in [`media/README.md`](../../media/README.md).
**Scope:** QEMU/OVMF and Windows development-host output for the approved
uniprocessor reference scope. This is not physical-hardware evidence and not a
release-readiness claim. The evidence labels are defined in
[EVIDENCE-LABELS.md](../development/EVIDENCE-LABELS.md).

All images below are real output. `media/screenshots/boot/boot-normal.png` is a
QEMU framebuffer capture made with the QEMU monitor `screendump` command. The
other PNG files are labeled, verbatim transcriptions of saved QEMU serial or
host-test log lines with original line numbers, created with a local Pillow
renderer; they are not UI screenshots, mockups or reconstructed results. Where
two log excerpts are shown, the omitted gap is marked in the image. Each image
records its source path and source SHA-256 in its footer. Log-derived images
live under `media/evidence/logs/` or `media/evidence/test-results/`, not under
screenshots.

The boot screenshot was recaptured from the final clean candidate ISO built
from `6bc1900` (22,550,528 bytes, SHA-256
`b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`); the
framebuffer bytes and image SHA-256 are identical to the earlier capture. The
six-entry QEMU suite passed against that candidate on 2026-12-16, and all six
GitHub Actions jobs passed for `6bc1900` in run `49692611748`. The serial and
host-test excerpt images remain labeled records of the earlier 2026-12-15/16
capture runs; they are historical evidence and not the final candidate run.

## QEMU framebuffer captures

| Image | What it shows | Source and capture | Image SHA-256 |
| --- | --- | --- | --- |
| [terminal-qemu-ovmf.png](../../media/screenshots/boot/terminal-qemu-ovmf.png) | Native NOVA Terminal full-screen at 1024x768: dark NOVA background, Spleen 8x16 welcome/help hint, `nova>` prompt and vertical insertion caret after boot self-tests. | Captured with `python core/capture_evidence.py --iso build/candidate/nova-os-uefi-candidate.iso --entry normal --marker "[TERMINAL] Prompt ready." --output media/screenshots/boot/terminal-qemu-ovmf.png --settle 1.0` from the Terminal candidate ISO; QEMU HMP `screendump <path> -f png`; 5,147 bytes. QEMU/OVMF evidence only, not physical hardware. Serial log: `build/reports/qemu/capture-normal-20261216-092754.log`. | `dbd3a07fc203cc26382af6a7a2d264ddc43e776cf8e662f2f4ef68c81ff448b7` |
| [boot-normal.png](../../media/screenshots/boot/boot-normal.png) | NOVA OS 1024x768 boot screen after the normal Limine entry: framebuffer ready, Limine, UEFI, x86-64, version 0.0.1 and "NOVA KERNEL IS ALIVE". | Captured with `python core/capture_evidence.py --entry normal --output media/screenshots/boot/boot-normal.png --serial-log <temporary-log>` after `[GRAPHICS] NOVA screen rendered.` appeared. QEMU HMP `screendump <path> -f png`; 5,860 bytes. QEMU/OVMF evidence only, not physical hardware. Recaptured from the final candidate ISO built from `6bc1900` (SHA-256 `b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`); the framebuffer bytes match the original interim capture (`1e2b0240...`). | `cc6c2f03888924705924430769622393fc0b4f4a06071945dc8821b4b9b40e2b` |

## Labeled log-excerpt images

The QEMU serial excerpt source is `build/reports/qemu/boot-20261215-191255-normal.log`
(serial log of the normal entry, interim candidate, 2026-12-16; source SHA-256
`499db1dd55936f4c219b98a155fe489904e582c6126e88f2d851e54d26591ecd`; historical
capture, retained as labeled evidence). The host
test excerpt source is `build/memory-tests.log` from
`cargo test -p nova-memory` on the Windows host (source SHA-256
`1dc6477bfc9a32de010ed06d92acbfccb30b0abb6309ed15405835cf54335030`).

| Image | What it shows | Source lines | Image SHA-256 |
| --- | --- | --- | --- |
| [process-scheduling-log.png](../../media/evidence/logs/process-scheduling-log.png) | Creation of concurrent PIDs 14 and 15, DF=1 syscall test, timer preemptions, exit codes 24/25, CR3/kernel-root state, frame reclamation and "User FPU/SSE isolation: passed." | Normal serial log, contiguous lines from `Created PID 14` through `Concurrent user process test passed.` | `30b4e27e0e3f5c781ce87ada22ed00a6be615caab27f92c99d3dbad7e75821a3` |
| [fpu-sse-isolation-log.png](../../media/evidence/logs/fpu-sse-isolation-log.png) | `[FPU] x87/SSE state enabled.` and the concurrent process test ending in `[SCHED] User FPU/SSE isolation: passed.` | Normal serial log, FPU line plus the concurrent-test block (gap marked). | `eab9f718c3afa16d8eb053f38631dcf6284f30a01865d42c73373d91d5250f76` |
| [process-lifecycle-log.png](../../media/evidence/logs/process-lifecycle-log.png) | Spawn/wait/yield counters and frame reclamation; four orphan cycles with four reaped descendants; invalid timer-frame and corrupted saved-slot tests with exact offending RIPs and reclaimed frames. | Normal serial log, spawn summary block plus orphan-through-saved-slot block (gap marked). | `b9cc583331924fa3b08441ee2cb4ac517fa90e746de08348a0beb836343da8ea` |
| [syscall-validation-log.png](../../media/evidence/logs/syscall-validation-log.png) | Unknown syscall number 99 rejection, ABI version `0x40e`, error count, 2,243 syscalls under preemption, two DF=1 `SYS_WRITE` results and concurrent exit codes. | Normal serial log, syscall entry test block plus preemption block (gap marked). | `ab605eff8b7344150d6aeb1bb63ded31e0ab98c07c0410330b7f8999cad8daa6` |
| [interrupt-keyboard-log.png](../../media/evidence/logs/interrupt-keyboard-log.png) | Local APIC timer calibration, PIT/IO APIC route counts, zero spurious/unhandled interrupts, duplicate-vector claim regression; eight injected keyboard events (A, B, Shift+X make/break), eight IRQ counts, zero unsupported bytes and zero overflows. | Normal serial log, IRQ block plus keyboard block (gap marked). | `432b1fcfb9c6aa04f542e503d7f77186aa707ed6ab21688af289d4060c71e51e` |
| [memory-failure-injection-tests.png](../../media/evidence/test-results/memory-failure-injection-tests.png) | Selected passing host tests for allocator exhaustion/capacity, page-zero reservation, tracked-frame release retry, unmap/destroy cleanup failure, adopted-table cleanup retry, rollback failure and pending-release retry, ending with `test result: ok. 311 passed; 0 failed`. | `cargo test -p nova-memory` output on the Windows development host; selected verbatim lines with source line numbers. | `063f2d67688c17017a357a79ae8eed1c67b1c4997da71c6954405623dcb69299` |

## Related records

- [KERNEL-COMPLETION-REPORT.md](KERNEL-COMPLETION-REPORT.md) — classification
  and evidence summary.
- [KERNEL-ARCHITECTURE-SCOPE.md](KERNEL-ARCHITECTURE-SCOPE.md) — approved
  uniprocessor reference scope and deferred features.
- [HARDWARE-VALIDATION-CHECKLIST.md](../hardware/HARDWARE-VALIDATION-CHECKLIST.md)
  — physical tests, all **NOT RUN**.
- [EVIDENCE-LABELS.md](../development/EVIDENCE-LABELS.md) — evidence label
  rules.

[Back to top](#nova-os-evidence-index-2026-12-16)
