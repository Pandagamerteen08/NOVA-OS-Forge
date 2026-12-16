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

### Terminal security, isolation and reliability hardening (2026-12-16)

- Added kernel-granted single-owner surface capability. `display_service` tracks
  `owner_pid`; the controlled kernel launch path grants it to the Terminal and
  lifecycle-test process records, every exit/fault/cleanup releases it, and
  `SYS_SURFACE_INFO`/`SYS_SURFACE_PRESENT` validate owner PID after argument
  and range checks. Valid unauthorized requests return `ERROR_PERMISSION` and
  cannot draw over the Terminal surface.
- Added explicit keyboard input ownership in the persistent service
  (`owner_pid`, set/release in the controlled path).   `SYS_KEY_READ`, blocking
  `input_wait` and event delivery require the recorded owner; another process
  cannot consume, impersonate or wait on Terminal input, while Ctrl+Alt+T,
  ordered modifier-aware delivery, bounded overflow behavior and HLT blocking
  are preserved. Queues clear on grant/release to prevent stale-event crossing,
  and the kernel wait suppresses scheduler mutation during its ring-0 HLT loop.
- Added a ring-3 security probe (`userland/terminal-security`) run by the normal
  kernel before Terminal launch with 38 malformed and unauthorized syscall
  checks across `SYS_SURFACE_INFO`, `SYS_SURFACE_PRESENT` and `SYS_KEY_READ`,
  including null/unmapped/kernel/noncanonical pointers, bad lengths, flags,
  reserved fields, zero/out-of-bounds/overflow rectangles, over-limit presents
  and unauthorized surface/input access. The exit-test Terminal also spawns the
  probe as a child while retaining live ownership, proving real ring-3
  `ERROR_PERMISSION` denial against an active owner.
- Added compile-time Terminal lifecycle test variants: one exit test (status 23)
  and one intentional contained vector-0xe user fault test, each verifying
  authorized surface access and kernel cleanup of process state, scheduler task,
  frames and both ownership capabilities. A separate ordinary survivor process
  runs after each failure to prove scheduler continuity. The normal boot runs
  these before launching the real Terminal and halts if any fail.
- Updated the QEMU harness markers and assertions for security self-tests,
  cross-process ownership denial while an owner is live, cleanup checks and
  survivors; the existing two exact vector-0xd containment checks are retained
  alongside the explicit new vector-0xe fault.

### Native Terminal MVP (2026-12-16)

- Added the native NOVA Terminal as a persistent full-screen ring-3 process
  launched immediately after the existing boot self-tests. The host-tested
  `crates/terminal` core provides the tokenizer/parser, single command registry,
  session/screen/editor/history and Spleen 8x16 ASCII glyph table; the static
  `userland/terminal` ELF is built by `kernel/build.rs` and embedded in the
  kernel.
- Implemented the six MVP commands (`help`, `clear`, `version`, `about`,
  `echo`, `history`) with registry-derived help/Tab completion, NOVA quoting and
  escape rules, argument validation, bounded history, clear-freeing edits and
  safe unknown/invalid input errors. External command loading and fake
  filesystem/current-directory commands remain absent.
- ABI `0x040f` adds `SYS_SURFACE_INFO`, `SYS_SURFACE_PRESENT` and `SYS_KEY_READ`.
  `kernel/src/display_service.rs` owns the live display and validates bounded
  XRGB8888 pixel rectangles (maximum 16,384 pixels per present); Terminal never
  receives framebuffer memory or device registers. `AddressSpace::copy_to_user`
  provides checked kernel-to-user copies.
- The PS/2 keyboard driver becomes a persistent service on the normal path with
  ordered modifier-aware events, a bounded queue, kernel Ctrl+Alt+T detection
  with repeat latch, and blocking `SYS_KEY_READ` with HLT wake (no busy-wait).
  Ctrl+Alt+T focuses the existing single Terminal instance and creates no
  duplicate; the QEMU harness injects it and requires one launch/PID/prompt.
- Added Spleen 8x16 2.3.0 (BSD-2-Clause, Frederic Cambus) under
  `assets/fonts/spleen/` with licence/attribution and reproducible bitmap
  conversion; replaced the boot-only 5x7 terminal text with lowercase, digits,
  punctuation, quotes, brackets and symbols at 1024x768.
- QEMU/OVMF normal test injects boot self-tests, Terminal launch, typed
  commands, quotes/escapes, `help`, `echo`, `clear`, `history`, unknown and
  invalid input, and Ctrl+Alt+T. Genuine screenshot:
  `media/screenshots/boot/terminal-qemu-ovmf.png`. New documentation:
  `documentation/terminal/TERMINAL-IMPLEMENTATION.md` and updated Terminal
  design/status/ABI/keyboard/graphics/desktop/index documents.
- Limits: single global keyboard queue and surface client, no per-process input
  focus, no scrollback paging UI, caret blink or resize test, no `system`,
  `memory`, `processes`, `uptime`, `date`, `reboot`, `shutdown`, tabs, mouse,
  desktop/compositor, external commands or physical-hardware validation.

### Closeout reconciliation, media organization and terminal design (2026-12-16)

- Reconciled the kernel closeout documents with the final code commit
  `6bc19008116324b8854e82af48b2cd521c7b78e5`, the clean candidate ISO
  (22,550,528 bytes, SHA-256
  `b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`) and
  CI run `49692611748` (all six jobs successful). Removed stale interim and
  "final handoff" wording while preserving historical records.
- Reorganized `media/` into the canonical screenshots, videos, diagrams and
  evidence tree. Log excerpts moved from `media/screenshots/evidence/` to
  `media/evidence/logs/`; the host test excerpt moved to
  `media/evidence/test-results/`. Removed `media/branding/`, empty obsolete
  categories and redundant placeholders. Branding remains under `assets/`.
- Added `media/README.md` with layout, evidence rules, provenance and licence,
  and refreshed the boot screenshot capture against the final candidate ISO
  (the framebuffer image bytes are identical). Evidence descriptions and links
  were updated in `documentation/reports/EVIDENCE-INDEX.md`.
- Added `documentation/terminal/TERMINAL-DESIGN.md`: capability audit, missing
  prerequisites, user-space terminal architecture, command-registry design,
  F10/Ctrl+Alt+T shortcut analysis, staged implementation plan and owner
  questions. At that point the terminal was not implemented; the owner approved
  the decisions and the MVP was implemented in the milestone above.

### Memory, lifecycle and documentation hardening (2026-12-16)

- Page-table ownership: `AddressSpace` traverses only owned table frames and
  owned leaf frames, rejects corrupted non-present leaf entries, and gates raw
  shared-table reads through active owned-tree membership, alignment, HHDM and
  canonical checks.
- Adopted page tables: unmap always reports the unmapped page and records
  pending cleanup; adopted tables can retry descendant release and surface
  remaining pending cleanup as an error. The active tree shares one static
deferred-release list across handles, `retry_adopted_cleanup` sweeps leftover
cleanup when `open_active` returns a new handle, and ECAM/EDU retry pending
cleanup before their handle drops.
- Process cleanup: failed address-space teardown is queued and retried;
  scheduler task slots are released through the cleanup path; missing PIDs are
  not queued; parent exit/fault reaps the descendant subtree.
- Scheduler containment: failed abort paths no longer leave a task `Running`;
  yield and wait paths with no runnable task contain the fault; the saved-slot
  resume-frame test uses a corrupted saved RIP and a dedicated rejection
  marker.
- APIC and BAR MMIO validation rejects any page that overlaps RAM or
  firmware-owned memory, including partial or non-page-aligned map entries,
  while accepting windows outside the firmware memory map like a PCI MMIO hole.
- Test harness: saved-slot start, rejection, reclaimed and passed markers;
  normal marker count is 129; the harness counts every
  `[SCHED] Concurrent user fault:` line and requires exactly two contained
  concurrent-user fault records.
- Tooling and docs: added `core/links.py` internal Markdown link and anchor
  checker integrated into `verify`, shared-tooling tests, and
  `core/capture_evidence.py` for genuine QEMU framebuffer captures. Added a
  genuine boot screenshot at `media/screenshots/boot/boot-normal.png` plus
  labeled verbatim log-excerpt images under `media/evidence/logs/` and
  `media/evidence/test-results/`, indexed in
  `documentation/reports/EVIDENCE-INDEX.md`.
- Removed the architecture diagram document and its active references, with
  no replacement diagram. Removed redundant `.gitkeep` markers from populated
  tracked subtrees (including the media directories that now hold tracked
  screenshots) and kept `.gitignore` files unchanged. Empty placeholder trees
  retain `.gitkeep`.
- Recorded the
  [kernel architecture scope report](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md)
  as the approved uniprocessor reference scope with advanced features deferred.

### Earlier kernel foundation work

- Per-task x87/SSE context switching with eager `FXSAVE`/`FXRSTOR`, `CR4.OSFXSR`
  and `CR4.OSXMMEXCPT` setup after CPUID checks, and QEMU isolation checks for
  `XMM0`, `MXCSR` and the x87 control word across preemption.
- Bounded `SYS_SPAWN`, `SYS_WAIT`, `SYS_YIELD` and `SYS_GETPPID` process
  lifecycle with parent/child tracking, a `Blocked` scheduler state, child
  reaping and ABI version `0x040e`.
- Syscall and scheduler return-frame validation: exact user selectors,
  canonical RIP/RSP and RFLAGS sanitization on syscall, resume and live timer
  returns. The QEMU user test attempts `RFLAGS.NT` and verifies survival.
- Memory hardening: cross-type memory-map overlap rejection, order-independent
  physical page-zero reservation, cloned page-table leaf validation, page-table
  store error cleanup, retryable address-space teardown and running-process
  destroy rejection.
- Kernel v1 baseline: concurrent ring-3 timer preemption, isolated user address
  spaces, locked kernel heap, read-only ATA/GPT/partition/FAT stack and mount
  boundary, PS/2 keyboard input, bounded boot logging, PCI/ACPI resources, and
  QEMU `edu` MSI/DMA tests.

## Validation observed for the current tree

Code evidence is for commit `6bc1900`; documentation and media changes after
that commit are verified by the repository and documentation checks below.

| Check | Result |
| --- | --- |
| Host workspace | **PASS** — 1,087 tests, 0 failed (`cargo test --workspace --exclude nova-kernel`) at `6bc1900`. |
| Formatting | **PASS** — `cargo fmt --all -- --check` at `6bc1900`. |
| Host and freestanding checks | **PASS** — host and `x86_64-unknown-none` checks at `6bc1900`. |
| Host, freestanding and test-kernel Clippy | **PASS** — host, freestanding, `block-test`, `exception-test` and `page-fault-test`, all with `-D warnings` at `6bc1900`. |
| Repository verification | **PASS** — `python core/cli.py verify`. |
| Internal links and anchors | **PASS** — `python core/cli.py links`. |
| Shared tooling tests | **PASS** — 50 Python tests passed (`python -m unittest discover -s core -p 'test_*.py'`). |
| Language summary | **PASS** — regenerated after staging; `python core/cli.py languages --check`. |
| Line-count report | **PASS** — regenerated after staging; `python core/cli.py line-counts --check`. |
| Markdown lint | **PASS** — `npx --yes markdownlint-cli2@0.24.2`. |
| QEMU six-entry suite | **PASS** — normal, exception, page_fault, block, driver and dma passed on 2026-12-16 against the clean candidate ISO from `6bc1900`; logs in `build/reports/qemu/`. |
| CI | **PASS** — run `49692611748` at `6bc1900`: all six GitHub Actions jobs successful. |
| Physical hardware | **NOT RUN** — no physical-hardware validation. |

## Artifacts

- Candidate ISO: `build/candidate/nova-os-uefi-candidate.iso`
  - Size: 22,550,528 bytes.
  - SHA-256: `b8a3b5f6818850c8d709e9e7d1343cc15680b51e31a09ca5e16c8a8e34578dff`.
  - Source: clean commit `6bc1900` (`source_dirty: false`); manifest in
    `build/candidate/nova-os-uefi-candidate.json`, matching `.sha256` file.
  - State: six-entry QEMU suite passed; CI run `49692611748` passed; the
    candidate has **not** been promoted.
- Known-good ISO: `build/known-good/nova-os-uefi-working.iso`
  - Size: 18,962,432 bytes.
  - SHA-256: `a90508b4cd2a6de6a9837122a8becb98b7bbe0e83b9e802035e3ef6bc14549ad`.
  - State: unchanged.

ISO builds are not byte-for-byte reproducible. The candidate manifest is the
authoritative source association. Promotion needs explicit owner approval.

## Limits and next steps

- No physical-hardware validation; see the
  [hardware validation checklist](documentation/hardware/HARDWARE-VALIDATION-CHECKLIST.md).
- No SMP, IOMMU, KPTI, demand paging, copy-on-write, writable filesystem,
  general VFS, file syscalls, disk-backed ELF loading, signals or threads.
- Keyboard support is PS/2 scan-code set 1 only.
- NMI, double-fault and machine-check delivery remain unverified.
- The candidate remains unpromoted.

**Classification:** Kernel foundation complete for the approved uniprocessor
reference scope, physical hardware validation outstanding.

The current readiness record and approved scope are in
[KERNEL-COMPLETION-REPORT.md](documentation/reports/KERNEL-COMPLETION-REPORT.md),
[KERNEL-ARCHITECTURE-SCOPE.md](documentation/reports/KERNEL-ARCHITECTURE-SCOPE.md),
[TESTING-STRATEGY.md](documentation/testing/TESTING-STRATEGY.md) and
[EVIDENCE-INDEX.md](documentation/reports/EVIDENCE-INDEX.md).
