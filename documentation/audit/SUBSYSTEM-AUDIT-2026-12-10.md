# NOVA OS Subsystem Audit

**Date:** 2026-12-10
**Audited commit:** `aa9147c0a81fab2941a90b439f4b89282f4a890c`
**Final commit:** `9e492e6`, on `main`
**Baseline before this documentation work:** `3eeb6a77de6d5c55ca6127be4c70a70816f92776`

> The measurements in this file were taken at `aa9147c`. The only change
> between that commit and `9e492e6` is documentation text, so every code fact
> here still holds. The work was later fast-forwarded onto `main`, which is now
> the only development branch. See section 3.1.
>
> **Update, 2026-12-10:** K1 was implemented after this audit. The kernel now
> requests and validates the Limine memory map and the Higher Half Direct Map
> (HHDM) offset; QEMU reported 36
> entries, 463 MiB usable and HHDM offset `0xffff800000000000`. The statements
> below remain the record of the audited commit.

This audit extends
[`REPOSITORY-AUDIT-2026-12-10.md`](REPOSITORY-AUDIT-2026-12-10.md). That
document recorded the pre-Phase-2 state and is now partly historical. This one
records what the code actually does, what it does not do, and what the checks
proved when they were run.

Nothing was modified to produce this report except the documents listed at the
end.

---

## 1. Method and evidence

What was executed, and the result:

| Command | Result | Evidence type |
| --- | --- | --- |
| `git status --short --branch` | clean, on `docs/reconciliation` | run |
| `git log`, `git branch -avv`, `git ls-remote` | see section 3 | run |
| `cargo fmt --all -- --check` | exit 0 | run |
| `cargo test --workspace --exclude nova-kernel` | 105 passed, 1 failed (first run) | run |
| `cargo test -p nova-graphics --lib` | 106 passed, repeated 8 times after the failure | run |
| `cargo check --workspace --exclude nova-kernel` | exit 0 | run |
| `cargo check --workspace --target x86_64-unknown-none` | exit 0 | run |
| `cargo clippy --workspace --exclude nova-kernel --all-targets -- -D warnings` | exit 0 | run |
| `cargo clippy --workspace --target x86_64-unknown-none -- -D warnings` | exit 0 | run |
| `scripts/Verify-Project.ps1` | exit 0 | run |
| `scripts/Check-Environment.ps1` | exit 0, all tools ready | run |
| `scripts/Build-NOVA.ps1` | exit 0, ISO produced and validated | run |
| `scripts/Test-NOVA.ps1` | exit 0, all three serial markers present | run |
| GitHub Actions run `48447653972` on PR #1 | success | CI |
| Physical hardware boot | not attempted | not run |

### The one test failure

First full run of the workspace tests:

```text
---- tests::clips_line_crossing_boundaries stdout ----
assertion `left == right` failed
  left: 59
 right: 16
  at crates\graphics\src\tests.rs:554
test result: FAILED. 105 passed; 1 failed
```

The test draws a line from `(-100, -100)` to `(200, 200)` into a 16x16
framebuffer and expects exactly 16 painted pixels. It observed 59.

It did not reproduce:

- 15 runs of that test alone: 0 failures.
- 8 later runs of the full graphics suite: 0 failures.
- 4 of those runs single-threaded: 0 failures.

Honest conclusion: **the graphics test suite is not proven deterministic.**
Either the failure is a rare rasterizer defect, or the test shares state in a
way that the parallel runner exposes rarely. It is open. It must be explained
before the "106 tests pass" claim is used as evidence again.

Not investigated, for lack of time in this audit: running the suite under Miri,
adding a fixed seed or a stress loop, and checking whether heap reuse can place
two test framebuffers at overlapping addresses.

---

## 2. Repository inventory

106 tracked files. Built by `git ls-files`.

### Root

| Path | Role | Status |
| --- | --- | --- |
| `Cargo.toml` | Workspace, 16 members, edition 2024, GPL-3.0-or-later | Verified |
| `Cargo.lock` | Lock file | Verified: **zero external crates** |
| `rust-toolchain.toml` | stable, rustfmt, clippy, `x86_64-unknown-none` | Verified |
| `rustfmt.toml` | edition 2024, width 100 | Verified |
| `.cargo/config.toml` | static relocation, kernel code model, linker script | Verified |
| `.gitattributes`, `.gitignore` | line endings, build and target exclusion | Verified |
| `LICENSE`, `LICENSES.md` | GPL-3.0 text, project licence statement | Verified |
| `README.md` | Project overview | Verified, reconciled |
| `PROJECT-STATUS.md` | Current state | Verified, reconciled |
| `ROADMAP.md` | Permanent roadmap | New |
| `architecture/README.md` | CPU port boundary | Verified |
| `boot/limine/limine.conf` | Boot entry, 1024x768x32 | Verified |
| `.vscode/*` | Editor settings and 8 tasks | Verified |
| `.github/workflows/rust-check.yml` | CI | Verified |

### `kernel/` (410 lines)

| File | Role | Status |
| --- | --- | --- |
| `src/main.rs` (274) | Entry, Limine requests, boot screen, panic, halt | Verified by boot test |
| `src/lib.rs` (16) | Name, version, architecture, stage constants | Verified |
| `src/serial.rs` (120) | COM1 polling UART, 38400 baud, 8N1 | Verified by serial markers |
| `linker.ld` (78) | Higher-half layout, separate PHDRs | Verified by boot |

### `crates/` (16 members)

| Crate | Lines | Status |
| --- | --- | --- |
| `nova-graphics` | 1118 + 1392 tests | Verified, one open test failure |
| `nova-boot-protocol` | 167 | Verified (types only, no logic to test) |
| `nova-audio` | 4 | Scaffold |
| `nova-device-manager` | 4 | Scaffold |
| `nova-drivers` | 4 | Scaffold |
| `nova-filesystem` | 4 | Scaffold |
| `nova-hal` | 4 | Scaffold |
| `nova-input` | 4 | Scaffold |
| `nova-logging` | 4 | Scaffold |
| `nova-memory` | 4 | Scaffold |
| `nova-networking` | 4 | Scaffold |
| `nova-process` | 4 | Scaffold |
| `nova-security` | 4 | Scaffold |
| `nova-storage` | 4 | Scaffold |
| `nova-time` | 4 | Scaffold |

Each scaffold is `#![no_std]` plus one `pub const MODULE_NAME`. They exist so
the workspace shape is stable. They implement nothing.

### `scripts/` (1458 lines)

`Build-NOVA.ps1` (485), `Test-NOVA.ps1` (241), `Check-Environment.ps1` (242),
`Clean.ps1` (134), `Verify-Project.ps1` (138), `Run-NOVA-VM.ps1` (98),
`Format.ps1`, `Test.ps1`, `Check-Workspace.ps1`. All were read. All except
`Run-NOVA-VM.ps1` were executed during this audit; `Run-NOVA-VM.ps1` opens a
graphical window and was not run.

### `tools/` (21 files, protected)

Limine 12.11.3 payloads and source, OVMF `edk2-stable202605-r1` payloads, and
two NOVA-written README notes. Checksums are in
[`../../third-party/INVENTORY.md`](../../third-party/INVENTORY.md).

### `documentation/` (29 Markdown files including the new set)

Architecture, standards, decisions, research, plans, audit.

### Other

`licenses/CC-BY-4.0.txt`, `third-party/INVENTORY.md`.

---

## 3. Git and branch state

| Item | Value |
| --- | --- |
| Current branch | `docs/reconciliation` |
| Upstream | `origin/docs/reconciliation` |
| HEAD | `aa9147c` |
| Commits ahead of `main` | 2 |
| Commits behind `main` | 0 |
| Working tree | clean |
| Untracked files | 0 |
| Ignored entries | 2109 (mostly `target/`) |
| Branches local | `main`, `docs/reconciliation` |
| Branches remote | `origin/main`, `origin/docs/reconciliation` |
| `main` | `3eeb6a7` |
| Open pull requests | 1 (PR #1, "docs: repository audit, architecture alignment and engineering documentation") |
| Latest CI on the branch | run `48447653972`, conclusion `success` |
| Default branch | `main` |

Phase Two **was** committed and pushed: two commits on a temporary feature
branch, with a green pull-request check. Those commits are now part of `main`.

### 3.1 Final state after the branch consolidation

On 2026-12-10 the temporary branch `docs/reconciliation` was fast-forwarded
into `main` at the owner's instruction. No merge commit was created, no history
was rewritten, and no file changed during the move. The table above describes
the repository as it stood while the audit was performed; from that point the
single development branch is `main`.

The remote branch `origin/docs/reconciliation` and pull request #1 still exist
on GitHub. Nothing was pushed after the consolidation. Closing the pull
request or deleting the remote branch is an owner action.

No work is stranded. No file is untracked or unintentionally excluded.

`.gitignore` is appropriate: it excludes `target/`, `build/`, `.freebuff` and
editor state, and it deliberately does not exclude `*.efi`, `*.fd` or `*.bin`.
No generated file is tracked.

Recommended branch name for the next implementation task: `feat/kernel-state`,
because the first real milestone is the kernel owning its own GDT, IDT, stack
and memory map.

---

## 4. Subsystem status matrix

Each subsystem is classified with one of the required categories.

| Subsystem | Category | Evidence |
| --- | --- | --- |
| Build scripts | Implemented and verified | All nine scripts read; eight executed |
| CI workflow | Implemented, partially tested | Runs checks and tests; no Clippy, no boot test |
| Boot path (Limine + UEFI) | Implemented and verified | Boot test passed, serial log inspected |
| Kernel entry and serial | Implemented and verified | Three serial markers present |
| Kernel machine state (GDT/IDT/stack) | Planned but not implemented | No code exists |
| Framebuffer graphics | Implemented and verified | Tests and boot render; one flaky test |
| Text rendering | Implemented, adequately tested | 30+ text tests, pixel-exact |
| Boot screen layout | Implemented, untested | No automated check of the picture |
| Limine memory map | Planned but not implemented | No request declared |
| Memory management | Scaffold only | 4-line crate |
| Interrupts and exceptions | Planned but not implemented | Interrupts disabled in `halt` |
| Scheduling and processes | Scaffold only | `nova-process` 4 lines |
| HAL | Scaffold only | `nova-hal` 4 lines |
| PCI / hardware discovery | Planned but not implemented | No code |
| Drivers and device manager | Scaffold only | Both 4 lines |
| Storage and filesystems | Scaffold only | Both 4 lines |
| Input | Scaffold only | 4 lines |
| Audio | Scaffold only | 4 lines |
| Networking | Scaffold only | 4 lines |
| Security and permissions | Planned but not implemented | Policy document only |
| Logging and time services | Scaffold only | Both 4 lines |
| Application framework | Planned but not implemented | No code |
| Desktop environment | Planned but not implemented | Documents only |
| Native applications | Planned but not implemented | Documents only |
| Scripting and runtimes | Planned but not implemented | No code |
| Installer and recovery | Planned but not implemented | Empty reserved directories |
| GPU support | Blocked by architecture | No PCI, no memory management |
| Additional CPU architectures | Planned but not implemented | One document |
| Third-party compatibility | Planned but not implemented | One document |

Duplicated or unnecessary: none in code. Three documentation files were
reduced to pointers during Phase Two because they duplicated the master
document. Four empty top-level directories remain as reserved names.

Obsolete or abandoned: `build/known-good/Cargo.toml` is a stray local file
inside an untracked build directory. Nothing tracked is abandoned.

---

## 5. Kernel in detail

What it does, in order:

1. `_start` writes eight serial lines: banner, entry point, architecture,
   bootloader, serial interface, initialization started, framebuffer requested.
2. Reads `FRAMEBUFFER_REQUEST.response` with `read_volatile`.
3. Calls `Display::from_limine`.
4. On success: writes resolution, pitch and bpp to serial, renders the boot
   screen, writes "NOVA screen rendered".
5. On failure: writes one of five specific error messages.
6. Writes "NOVA kernel is alive" and halts with `cli; hlt`.

What it does not do:

- It declares only three Limine requests. A memory map request and an HHDM
  request are absent, so the kernel has no idea what memory it may use.
- It never enables interrupts (`sti` appears nowhere).
- It builds no GDT, IDT, TSS or stack. It runs on whatever Limine left.
- It reads no ACPI table.
- It has no allocator of any kind.
- `write_number` is `unsafe fn` only because it calls `serial::write_byte`; it
  performs no pointer arithmetic.

Risk to record: every one of these is normal for a first-boot milestone, but
each is a prerequisite for the next one. The kernel is not "almost an
operating system"; it is a verified boot demonstration with a graphics call.

---

## 6. Graphics subsystem audit

### 6.1 What is genuinely implemented

**Framebuffer validation.** `Display::from_limine` rejects:

| Check | Rejected when |
| --- | --- |
| Response | Null pointer |
| Framebuffer list | Count zero, null array, null entry |
| Dimensions | Width or height zero, or larger than `i32::MAX` |
| Pixel format | bpp is not 32, or memory model is not RGB |
| Pitch | Smaller than `width * 4`, or not a multiple of 4 |
| Size | `pitch * height` overflows `usize` |
| Address | Null, or not 4-byte aligned |
| Colour masks | A channel size is 0 or over 8, a shift plus size exceeds 32, or two channels overlap |

**Checked writes.** `Framebuffer::checked_offset` rejects out-of-range
coordinates and uses `checked_mul` and `checked_add`. `write_pixel` and
`fill_row` both go through it, so no draw-time arithmetic can wrap. The row
fill also checks the end of its span. This is the strongest part of the crate.

**Clipping.** Rectangles are clipped to exclusive visible bounds. Lines use
outcodes and an `i128` interpolation helper, so extreme coordinates cannot
overflow. Circles that do not touch the display, or whose radius exceeds width
plus height, are skipped rather than looping for millions of steps.

**Primitives.** `clear`, `draw_pixel`, `fill_rect`, `draw_rect`,
`draw_horizontal_line`, `draw_vertical_line`, `draw_line` (Bresenham),
`draw_circle` (midpoint), `fill_circle`, `draw_char`, `draw_text`,
`draw_text_centered`, `measure_text`. Colour packing respects the reported
channel sizes and shifts, so it is not hard-coded to one layout.

**Text.** 5x7 bitmap, one-pixel gap, two-pixel line gap, scale factor applied
by filling scaled rectangles, lowercase folded to uppercase, `\n` starts a new
line, `\r` ignored in both draw and measure, unknown characters draw a
question mark.

**Tests.** 106 tests. They assert pixel values, guard words after the buffer,
clipping behaviour, boundary cases, fallbacks, measurement and offset
overflow. They are real tests, not "does not panic" tests.

### 6.2 What is missing

| Missing | Consequence |
| --- | --- |
| Surface abstraction | No way to draw into an off-screen buffer |
| Back buffer / double buffering | Every draw is visible immediately; tearing is possible |
| Damage tracking | Every frame must redraw everything |
| Alpha blending | No transparency, no anti-aliasing |
| Pixel formats other than 32-bit RGB | 24-bit, 16-bit and indexed formats are rejected |
| Rotation handling | Limine's `upright_rotation` is ignored; a rotated panel will render sideways |
| Multiple framebuffers | Only the first is used; no multi-monitor |
| Mode enumeration or setting | The resolution comes from the boot configuration |
| Font size or style | One 5x7 face, no bold, italic or larger sizes |
| Glyph coverage | Missing `!`, `,`, `(`, `)`, `+`, `=`, `@`, quotes, `%`, `#`, `*`, `?` is the fallback |
| Performance | One volatile write per pixel; no row memset, no write combining |
| Concurrency | `Display` is `Send`-ambiguous and holds a raw pointer; two writers would race |

### 6.3 Distinctions that must not be blurred

| Concept | Present? |
| --- | --- |
| Basic framebuffer graphics | Yes |
| Software rendering of primitives | Yes |
| A general graphics API | No |
| A compositor or windowing system | No |
| Hardware-accelerated graphics | No |
| A GPU driver | No |
| A desktop environment | No |

The boot screen is a framebuffer drawing. It is not evidence of any of the
lower four items.

### 6.4 Recommended graphics order

Ordered by dependency and risk:

1. **Explain the flaky line test.** A rasterizer that sometimes paints 59
   pixels instead of 16 cannot be built on.
2. **Add a `Surface` type.** Width, height, pitch, format, backing storage and
   clip rectangle, separate from the framebuffer address. Pure refactor with
   the existing tests as the safety net.
3. **Add a back buffer.** Allocate an off-screen surface and present it with
   one row copy. This requires a heap, so it follows memory management.
4. **Damage tracking.** Record dirty rectangles, present only those.
5. **Alpha blending.** Straight alpha on 32-bit RGB, with a test per edge
   case.
6. **Rotation and multi-display.** Apply `upright_rotation`; iterate all
   framebuffers.
7. **Font work.** Add the missing punctuation and a second size before any
   desktop text is designed.
8. **Compositor and window manager.** After the above and after input exists.
9. **Display mode control and GPU work.** Last, and only with owner approval.

Steps 1 and 2 do not need a heap or a GPU. Steps 3 and later do.

---

## 7. Documentation consistency report

Checked: every tracked Markdown file, links, tables, headings, claims.

Resolved in Phase Two (branch `docs/reconciliation`):

- Two-mode operating model replaced by one mode plus profiles.
- "Rust-first" replaced by a language-neutral policy.
- Configuration formats separated from programming languages.
- Application names marked as working examples.
- Twenty-two non-existent directories marked as reserved.
- False "firmware is ignored by Git" statement corrected in `BOOT-PLAN.md`.
- Duplicate architecture, port and hardware documents reduced to pointers.
- Status document extended with scaffold crates and CI gaps.
- Third-party inventory created.

Still open after this audit:

| # | Issue | Location | Recommendation |
| --- | --- | --- | --- |
| D-1 | "106 tests pass" is no longer a safe claim | `documentation/audit/REPOSITORY-AUDIT-2026-12-10.md`, graphics row | Note the open failure until it is explained |
| D-2 | Graphics architecture lists planned APIs without saying that none exist | `documentation/graphics/GRAPHICS-ARCHITECTURE.md` | Add a one-line current-state note |
| D-3 | Testing strategy does not mention flaky-test policy | `documentation/testing/TESTING-STRATEGY.md` | Add a rule: a flaky test blocks a merge |
| D-4 | No desktop architecture document | `documentation/desktop/` | Added by this audit |
| D-5 | No application architecture document | no directory | Added by this audit |
| D-6 | Roadmap was only inside the master document | root | `ROADMAP.md` added; master document should point to it |
| D-7 | No document states the current GitHub language split | none | Covered by the language report |
| D-8 | `tools/ovmf/README.md` still says the firmware is ignored | protected path | Owner decision only |

Formatting observations:

- All tables observed are well formed.
- Line lengths are mostly inside 100 characters.
- All relative links resolve; the link check was run.
- Fenced code blocks are labelled where a language applies.
- Document names follow the uppercase-hyphen convention except the new
  `ROADMAP.md`, which is a root file and matches `README.md`.

---

## 8. Verification matrix

| Check | Available | Runs in CI | Ran now | Result |
| --- | --- | --- | --- | --- |
| Formatting | Yes | Yes | Yes | Pass |
| Host workspace check | Yes | Yes | Yes | Pass |
| Freestanding check | Yes | Yes | Yes | Pass |
| Workspace tests | Yes | Yes | Yes | 105/106 once, then 106/106 |
| Clippy, host | Yes | **No** | Yes | Pass |
| Clippy, freestanding | Yes | **No** | Yes | Pass |
| Structure verification | Yes | Yes | Yes | Pass |
| Environment check | Yes | No | Yes | Pass |
| ISO build | Yes | **No** | Yes | Pass |
| QEMU boot test | Yes | **No** | Yes | Pass |
| Graphical screenshot check | Manual | No | No | Not run |
| Physical hardware | No | No | No | Not run |
| Integration tests | None exist | No | No | Not available |
| Benchmarks | None exist | No | No | Not available |

Build output produced during this audit:

- `build/candidate/nova-os-uefi-candidate.iso`, 4,874,240 bytes, SHA-256
  `dcce3d2dc2dfc3f963ca71e4c4c310f015d1181378e649db03561dcb3405f886`.
- The previous candidate was preserved as `nova-os-uefi-previous.iso`.
- Boot serial log: `build/reports/qemu/boot-20261209-203146.log`.
- Serial output confirmed `Resolution: 1024x768`, `Pitch: 4096 bytes, 32 bits
  per pixel.`

The boot test proves the kernel ran and drew without a validation error. It
does not prove the picture is correct. No screenshot was taken in this audit.

---

## 9. Risks ranked

1. **The kernel has no memory map.** Anything that allocates will guess.
2. **The flaky graphics test.** The check chain is not trustworthy until it is
   explained.
3. **The framebuffer pointer outlives its guarantee.** Once the kernel installs
   page tables, a naive switch will fault on the next draw.
4. **Kernel state is borrowed from the bootloader.** No GDT, IDT or stack it
   owns.
5. **CI does not run Clippy or the boot test**, so a regression in either can
   land unnoticed.
6. **Thirteen scaffolds look like subsystems.** A new contributor may assume
   they work.
7. **No integration test exists**, so crates are only tested in isolation.

---

## 10. Files changed by this audit

New:

- `ROADMAP.md`
- `documentation/audit/SUBSYSTEM-AUDIT-2026-12-10.md`
- `documentation/audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md`
- `documentation/desktop/DESKTOP-ARCHITECTURE.md`
- `documentation/applications/APPLICATION-ARCHITECTURE.md`

Modified:

- `documentation/audit/REPOSITORY-AUDIT-2026-12-10.md` (correction note only)
- `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md` (roadmap pointer only)

No code, script, tool, licence or build output was changed.
