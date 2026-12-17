# Changelog

<!-- markdownlint-disable MD024 -->

This is a rolling changelog. It describes the latest meaningful project state.
When a new meaningful update replaces this one, the older entry can be
overwritten. Git commits, pull requests and tags keep the historical record; a
date is not used as a cumulative release history.

## Current state (2026-12-16)

NOVA OS is an experimental, pre-1.0 x86-64 operating system. It is **not** a
usable general-purpose OS. Kernel v1 targets its declared single-processor,
QEMU-supported profile. Physical-hardware verification is outstanding.

### Scheduler blocking and sleeping milestone (2026-12-16)

- Added the shared `nova-sched` policy crate and kernel integration for
  explicit Ready, Running, Blocked and Sleeping task states, a fixed
  `KeyboardInput` wait descriptor, timed sleeps, a dedicated idle stack and
  round-robin timer preemption with EOI before any switch.
- `SYS_KEY_READ` now blocks the Terminal task when the keyboard queue is empty
  instead of spinning with scheduler mutation suppressed. The keyboard IRQ
  only queues an event and wakes the exact blocked owner. Resume context
  revalidates ownership, process state, address space and writable user range
  before peeking, copying and popping; a copy fault keeps the event queued and
  revocation returns `ERROR_PERMISSION`.
- Parent exit/fault cleanup now cancels blocked and sleeping descendant waits,
  clears the slot and rejects stale wakes. Tests cover immediate read, blocking
  input with a survivor task, copy fault, revocation, blocked-frame corruption,
  sleep timer, wait idle, cleanup while sleeping, cleanup while blocked and
  MXCSR rejection. A test-only 250-tick fallback keeps manual boots from
  hanging; the QEMU harness rejects the fallback marker.
- Fixed MSI destination addressing to use the validated bootstrap processor
  local APIC ID instead of hardcoded zero, required a running process in
  `SYS_WRITE`, and tightened harness key-injection timing and the driver/DMA
  phase-boundary handling.
- Updated scheduler, keyboard, process, syscall, security, testing, completion,
  readiness, status, roadmap, ISO/evidence and media documentation, and redrew
  the `keyboard-ownership.svg` and `process-lifecycle.svg` conceptual diagrams.

Validation on the current tree: 1,214 workspace tests, 114 Python tooling
tests, formatting, host/freestanding/kernel-feature Clippy, `nova verify`,
links, badge check, Markdown lint and `git diff --check` passed. The six-entry
QEMU/OVMF suite passed on 2026-12-16 against clean candidate ISO
`build/candidate/nova-os-uefi-candidate.iso` (23,678,976 bytes, SHA-256
`f2d3b1f3d0ee37dc9586ffa6d93249f4dae244ab714b97dd885c4337869ce719`) built from
`2080ca0`; the candidate is unpromoted and the known-good ISO remains
18,962,432 bytes, SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
Physical hardware is **NOT RUN**.

### Editor target, freestanding linker and repository tooling cleanup (2026-12-16)

- Configured `.vscode/settings.json` so rust-analyzer analyzes and runs Clippy
  for `x86_64-unknown-none` without forcing host crates or host tooling onto
  the freestanding target.
- Hardened `kernel/build.rs`: every direct userland rlib and ELF build uses
  `x86_64-unknown-none`, a host-target kernel build is rejected, ELF links use
  `rust-lld` with the target-supplied GNU linker flavor, and each output is
  validated as an ELF64 x86-64 executable.
- Fixed `scripts/windows/Test.ps1` to exclude `nova-kernel` from host tests and
  aligned `scripts/unix/run-host-checks.sh` with the freestanding Clippy
  variants.
- Removed the obsolete tracked-file reporting tool, its CLI command, tests,
  generated report, CI step and documentation references. The unrelated
  `.gitkeep` placeholder invariant is preserved in `core/test_repository.py`.

Validation at that milestone: 1,201 workspace tests, 94 Python tooling tests,
formatting, host/freestanding/feature Clippy, Windows security-probe ELF build,
`nova verify`, links, badge check, Markdown lint and `git diff --check` passed.
The embedded userland ELF hashes are unchanged, so the `1af5432` candidate and
known-good ISOs were not rebuilt or changed.

### Terminal information commands, custom badges, language docs and media audit (2026-12-16)

- Added ABI `0x0410` with four bounded read-only syscalls (`SYS_SYSTEM_INFO`,
  `SYS_MEMORY_INFO`, `SYS_PROCESS_INFO`, `SYS_UPTIME_INFO`) and real Terminal
  commands `system`, `memory`, `processes` and `uptime`. All ten commands share
  one registry; unavailable data prints as unavailable, not zero. The ring-3
  probe now covers 43 malformed/unauthorized checks, and the normal QEMU entry
  verifies every command output and marker.
- Replaced the legacy badges with 30 custom NOVA SVG badges (15 static under
  `assets/badges/static/`, 15 generated under `assets/badges/generated/`), a
  tracked `data.json` snapshot, `core/badges.py`, `core/test_badges.py` and the
  `.github/workflows/badges.yml` refresh workflow. Old `nova-*.svg` badges were
  removed. The root README contains the complete collection; subsystem docs use
  only relevant groups.
- Removed the redundant generated language-reporting system: deleted
  `core/languages.py`, `documentation/LANGUAGES.md`, `scripts/unix/languages.sh`
  and the CLI/CI/test/script references. Added `documentation/languages/README.md`
  and 18 dedicated language pages, corrected `.gitattributes` to valid Linguist
  language names using hyphenated multi-word aliases, and documented that
  `.gitattributes` classification does not mean language support.
- Added six conceptual subsystem diagrams under `media/diagrams/`, moved the
  Terminal screenshot to `media/screenshots/terminal/terminal-qemu-ovmf.png`
  and recaptured it for ABI `0x0410`, added genuine `help` and information-command
  captures, and added complete serial, host-test, Python-test, manifest and QEMU
  validation evidence under `media/evidence/`. No video was added because the
  screenshots and logs show the static behavior clearly.
- Added an offline media-integrity check to `core/verify.py` and the Python test
  suite; rewrote `media/README.md` and `documentation/reports/EVIDENCE-INDEX.md`;
  updated README, status, roadmap, testing, ISO, hardware, Terminal and subsystem
  documentation.
- Follow-up audit fix: removed the redundant concurrent-scheduler gate from the
  read-only information syscall validation so any active ring-3 process with a
  live address space can call 13-16, added a Git-less filesystem fallback to the
  media-integrity check, exposed the shared Markdown mask helper, removed the
  unused media CLI entry, and captured clean Python test output. The candidate
  was rebuilt from clean `1af5432` and the six-entry QEMU suite was rerun.

Validation for `1af5432`: 1,201 workspace tests passed (`cargo test --workspace
--exclude nova-kernel -j 1`), 112 Python tooling tests passed, formatting,
host/freestanding/feature Clippy, `nova verify` (including media integrity),
links, badge check, Markdown lint and `git diff --check`
passed. The six-entry QEMU/OVMF suite passed on 2026-12-16 against clean
candidate ISO `build/candidate/nova-os-uefi-candidate.iso` (23,191,552 bytes,
SHA-256
`48e07d2617e620007a59ae850a08f57baad8a05791c6e732f7811f37c66b4d2a`); the
candidate is unpromoted. The known-good ISO remains 18,962,432 bytes, SHA-256
`a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
Physical hardware is **NOT RUN**. The pushed commit's CI result is tracked by
the validation badges and GitHub Actions; baseline `226c515` passed run
`49840335323`.

### Terminal security, isolation and reliability hardening (2026-12-16)

- Added kernel-granted single-owner surface and keyboard capabilities with
  `ERROR_PERMISSION` denial for valid unauthorized requests, and expanded the
  ring-3 probe to malformed and unauthorized syscall checks (now 43 checks with
  the read-only information calls).
- Added compile-time Terminal exit and intentional contained-fault variants with
  cleanup, survivor scheduling, orphan subtree reaping and saved-slot frame
  containment checks. The normal boot runs them before launching the real
  Terminal.
- Added updated QEMU markers and assertions. The existing two exact vector-0xd
  containment checks are retained alongside the explicit vector-0xe fault.

### Native Terminal MVP (2026-12-16)

- Added the native NOVA Terminal as a persistent full-screen ring-3 process
  launched after boot self-tests. The host-tested `crates/terminal` core
  provides parsing, one command registry, session/screen/editor/history and the
  Spleen 8x16 ASCII glyph table; `kernel/build.rs` builds the static
  `userland/terminal` ELF and embeds it in the kernel.
- Added ABI `0x040f` display and input calls (`SYS_SURFACE_INFO`,
  `SYS_SURFACE_PRESENT`, `SYS_KEY_READ`), a kernel display service with bounded
  XRGB8888 rectangles, and a persistent PS/2 keyboard service with Ctrl+Alt+T
  single-instance focus. ABI `0x0410` retains these calls and adds the four
  read-only information calls.
- Added Spleen 8x16 2.3.0 (BSD-2-Clause, Frederic Cambus) under
  `assets/fonts/spleen/` with licence, attribution and reproducible bitmap
  conversion. Genuine Terminal captures are under `media/screenshots/terminal/`.
- Limits: one keyboard queue and one surface/input owner; no `date`, `reboot`,
  `shutdown`, scrollback paging, caret blink, tabs, mouse, filesystem commands,
  external command loading, desktop/compositor or physical-hardware validation.

### Kernel-foundation closeout (2026-12-15/16)

- Kernel v1 is committed on `main`; the kernel-foundation completion pass is
  recorded at `6bc1900` with its own candidate ISO and validation run in the
  historical reports. That record is superseded for current repository evidence
  by the candidate and validation record above.
- No physical-hardware validation exists. SMP, IOMMU, KPTI, demand paging,
  copy-on-write, writable filesystems, general VFS/file syscalls, disk-backed ELF
  loading, networking, audio, GPU acceleration and desktop remain deferred.
