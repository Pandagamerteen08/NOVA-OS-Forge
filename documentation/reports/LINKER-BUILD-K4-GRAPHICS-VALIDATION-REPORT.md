# Linker, Build, K4 and Graphics Validation Report

> **Historical report note:** This records the 2026-12-12 validation at
> `b8514ca`. Old paths and commands such as `scripts/core/...`, `scripts/nova`,
> `nova languages` and removed language pages are historical, not current
> guidance; current build/test commands are in `AGENTS.md` and
> `DEVELOPMENT-WORKFLOW.md`.

**Date:** 2026-12-12
**Base commit:** `b8514ca` (`feat(irq): add local APIC timer and controlled I/O APIC route`)
**Scope:** linker-script discovery, cross-platform build tooling, x86-64 paging
validation, K4.4 interrupt completion, framebuffer validation and documentation.

## 1. Executive summary

The linker script was present, tracked and used. The actual discoverability
defect was its Git language attribute: the unquoted value
`linguist-language=Linker Script` was split by Git into two attributes, so
GitHub Linguist could not classify the file. It now uses the documented
hyphenated form, `linguist-language=Linker-Script`, and `nova verify` checks the
attribute.

The shared Python tooling already supported macOS, Linux, Windows and FreeBSD
through thin POSIX and PowerShell entry points. Two real defects were fixed:
the POSIX wrapper treated a Windows Store `python3` alias as Python, and the
PowerShell wrapper stopped on that alias's stderr before it could fall back.
Both now test each candidate interpreter first.

Paging required no implementation change. Its 417 workspace tests, live
walking, owned page tables, linker-layout checks and QEMU boots pass. The linked
kernel has page-aligned text, rodata, data and bss boundaries, with
`__kernel_end` equal to the page-aligned `__bss_end`.

K4.4 was completed before this assignment and is confirmed in this repository:
the local APIC timer delivered 3 ticks, the PIT route through the I/O APIC
delivered 10 interrupts, and spurious interrupts stayed at 0. All 10 CI jobs for
`b8514ca` passed.

The graphics implementation was already substantial. Its 106 host tests pass
and a QEMU screen dump shows the 1024x768 boot screen after the CR3 switch. One
undefined null dereference in `Display::from_limine` was fixed; the existing
null-response test now exercises defined behaviour.

No changes were committed or pushed as part of this assignment.

### Subsystem status before and after

| Subsystem | Before this assignment | After this assignment |
| --- | --- | --- |
| Linker script | Present at `kernel/linker.ld`, tracked, wired through Cargo; GitHub language attribute split into `Linker` and `Script` | Same source file and build path; `Linker-Script` classification, new documentation and a regression check |
| Host build tooling | Shared Python core with POSIX and PowerShell entry points; a Store `python3` alias could stop both entry points | Interpreter candidates are tested before use; host-specific missing-tool guidance; POSIX and PowerShell entry checks pass |
| Paging | K3.1 to K3.4 implemented and QEMU-verified; some current page-count claims still used K3.4 values | No paging code change; 417 tests pass; linked boundaries verified; current K4.4 values are 667 image pages and 17 switch frames |
| K4 interrupts | K4.1 to K4.4 complete; K4.4 CI result not yet confirmed in this assignment | K4.4 confirmed: 3 timer ticks, 10 PIT interrupts, 0 spurious; CI run 48923116981 passed 10/10 jobs |
| Framebuffer and graphics | Validated 32-bit RGB framebuffer, 106 host tests, boot-screen rendering | Null-response undefined behaviour fixed; 106 tests pass; QEMU screen dump confirms the rendered 1024x768 screen |
| Documentation | K4.4 records complete; linker visibility and current page counts not reconciled | Linker guide, tooling and graphics records, corrected current counts and this report |

## 2. Initial repository state

- `HEAD` and `origin/main` were at `b8514ca`.
- The K4.4 tree was clean at the start of the assignment.
- K4.4 CI run [48923116981](https://github.com/Pandagamerteen08/NOVA-OS-Forge/actions/runs/48923116981)
  completed with all 10 jobs successful.
- The K4.4 ISO build and normal boot had already passed.
- The repository already contained `kernel/linker.ld`, the shared tooling in
  `scripts/core/`, 417 workspace tests and 106 graphics tests.

A later unrelated edit to `NOTICE` appeared in the working tree during the
assignment. It was not made or reverted by this work and is excluded from the
assignment diff.

## 3. Linker script location and original visibility problem

The source file is:

```text
kernel/linker.ld
```

It is 1,559 bytes, tracked by Git, and not ignored:

```text
$ git ls-files kernel/linker.ld
kernel/linker.ld
$ git check-ignore -v kernel/linker.ld
(no output; exit status 1)
```

`build/known good ISO/kernel/linker.ld` is a stale ignored snapshot from an older
build. `build/` is ignored and excluded from VS Code search, but the source file
under `kernel/` is not. There is no `files.exclude` entry for it and no
`.git/info/exclude` entry.

The source is referenced by `.cargo/config.toml`:

```toml
[target.x86_64-unknown-none]
rustflags = [
    "-C", "relocation-model=static",
    "-C", "code-model=kernel",
    "-C", "link-arg=-Tkernel/linker.ld",
]
```

The original `.gitattributes` line was:

```text
*.ld text eol=lf linguist-language=Linker Script linguist-detectable=true
```

No ignore rule or editor setting hid the physical file. The visibility problem
was metadata: GitHub could not classify it as the `Linker Script` language.

## 4. Exact cause

Git attribute values end at whitespace, and Git has no escape for a space in
the value part. `git check-attr` showed the split:

```text
kernel/linker.ld: linguist-language: Linker
kernel/linker.ld: Script: set
```

`Linker` is not a Linguist language name. GitHub Linguist therefore could not
attach the file to the `Linker Script` language, even though the file existed
and linked correctly. The build was never using the wrong file.

## 5. Correction and verification

The attribute is now:

```text
*.ld text eol=lf linguist-language=Linker-Script linguist-detectable=true
```

Linguist's documented override syntax replaces whitespace in a language name
with hyphens. The result is:

```text
$ git check-attr -a -- kernel/linker.ld
kernel/linker.ld: text: set
kernel/linker.ld: eol: lf
kernel/linker.ld: linguist-language: Linker-Script
kernel/linker.ld: linguist-detectable: true
```

`scripts/core/verify.py` now rejects a missing or unquoted/space-separated
attribute. `nova verify` reports:

```text
[PASS] Linker script is explicitly classified and visible to Git.
```

The file remains a normal tracked source file. It was not moved, recreated or
generated. The build system still references the same path, and the linked
kernel still uses it.

Linked order and boundaries from the current ELF image:

```text
ffffffff80000000 R __kernel_start
ffffffff80001000 T __text_start
ffffffff80045000 R __rodata_start
ffffffff80052000 D __data_start
ffffffff80053000 B __bss_start
ffffffff8029b000 B __bss_end
ffffffff8029b000 B __kernel_end
```

Program headers are page-aligned and have the expected flags:

```text
LOAD vaddr ffffffff80000000 flags rw-   (Limine requests)
LOAD vaddr ffffffff80001000 flags r-x   (text)
LOAD vaddr ffffffff80045000 flags r--   (rodata)
LOAD vaddr ffffffff80052000 flags rw-   (data and bss)
STACK flags rw-
```

These values agree with the kernel layout validation and the paging policy.
The detailed contract is in
[`documentation/development/LINKER-SCRIPT.md`](../development/LINKER-SCRIPT.md).

## 6. macOS build-tooling status

The shared POSIX entry point is `scripts/nova`; the Python implementation is
host-independent. macOS fallback paths for Homebrew `xorriso` and QEMU are
present in `scripts/core/project.py`. The interpreter probe accepts Python 3.8
or newer.

CI for `b8514ca` ran the complete host-check job on `macos-latest` and it
passed. That covers formatting, host and freestanding compilation, workspace
tests, structure verification, language checks and both Clippy targets.

Not verified: a full macOS ISO build and QEMU boot. The repository does not
have a macOS boot job, and this assignment ran on Windows only. Do not read the
macOS host-check result as proof of a macOS QEMU boot.

## 7. Linux build-tooling status

The POSIX entry point is the documented Linux entry. CI for `b8514ca` passed:

- host checks on `ubuntu-latest`;
- normal QEMU boot validation on Linux;
- controlled exception validation on Linux;
- controlled page-fault validation on Linux.

The shared tooling uses only the Python standard library and POSIX path APIs.
`nova env` gives Debian/Ubuntu, Fedora/Arch-style package guidance through the
Linux message path. The `boot-linux` job installs `xorriso` and
`qemu-system-x86` explicitly.

The Linux checks were CI checks, not a local Linux run in this assignment.

## 8. Windows compatibility status

The original PowerShell scripts and `scripts/nova.ps1` remain available. The
local Windows results were:

- `scripts/nova.ps1 --help`: pass;
- shared `nova env`: pass;
- normal ISO build and QEMU boot: pass;
- controlled exception build and boot: pass;
- controlled page-fault build and boot: pass;
- host and freestanding Clippy: pass.

The interpreter probe now falls back from a non-working Store `python3` alias to
a working `python`, and from there to `py -3`. This preserves the Windows
command interface while removing a confusing startup failure.

The K4.4 CI run also passed the Windows host checks, normal boot, exception
test and page-fault test.

## 9. Paging validation results

No paging implementation change was needed. The existing K3.1 to K3.4 work is
complete and the current tests pass.

- `cargo test --workspace`: 417 passed, 0 failed. The memory crate has 238
  tests, including the paging and layout suites.
- `cargo check` for host and `x86_64-unknown-none`: pass.
- Host Clippy and freestanding Clippy with `-D warnings`: pass.
- The normal QEMU boot reports kernel layout validation, heap mapping, heap
  guard pages and the heap self-test.
- The linker symbols above are ordered, page-aligned and non-overlapping.
- The kernel layout validator and paging protection checks run at boot; a bad
  order, empty region, unaligned boundary or heap overlap would halt.

The K3.4 record reports 617 protected kernel image pages, 256 heap pages, 14
owned page-table frames and a live CR3 switch. Those are historical values.
The current K4.4 boot reports 667 image leaves (68 text, 13 rodata, 1 boot data
and 585 data), 256 heap pages, 17 owned switch frames and CR3 `0x162000`. The
current boot confirmed the layout and heap markers again.

## 10. Actual K4 milestone and completion status

The project is in **K4**, not K3.

- K4.1 ACPI MADT discovery: complete, QEMU-verified.
- K4.2 APIC base validation: complete, QEMU-verified.
- K4.3 PAT/uncacheable mapping and APIC register access: complete,
  QEMU-verified.
- K4.4 local APIC timer and controlled I/O APIC route: complete,
  QEMU-verified.
- K4.5 general IRQ registration and a scheduler tick: not started.

K4.4 is the current completed milestone. The claimed next work is a general IRQ
registry and a scheduler-usable tick, not another timer foundation.

## 11. Timer and interrupt implementation status

The K4.4 implementation is in:

- `kernel/src/arch/x86_64/interrupts.rs`;
- `kernel/src/arch/x86_64/idt.rs`;
- `crates/time/src/lib.rs`;
- `crates/apic/src/lib.rs`.

Safety order:

1. Mask both 8259 PICs.
2. Install and read back timer, I/O APIC and spurious gates.
3. Mask every local APIC LVT source.
4. Mask every I/O APIC redirection entry.
5. Program the PIT and the single IRQ0 route.
6. Start the local APIC timer.
7. Enable interrupts only for the bounded test.
8. Mask both sources, stop the PIT and clear `IF` before returning.

Vectors are `0x50` for the timer, `0x51` for the PIT route and `0xff` for the
spurious vector. Both real handlers send local APIC EOI. The test requires
three timer ticks and two PIT interrupts and uses a bounded TSC wait.

QEMU result:

```text
[IRQ] Local APIC timer ticks: 3
[IRQ] I/O APIC interrupts: 10
[IRQ] Spurious interrupts: 0
[IRQ] Controlled interrupt test passed.
[IRQ] Test sources masked; interrupts disabled.
```

Limits: no general registration table, no calibrated timer rate, no scheduler
tick, no SMP and no physical-hardware test.

## 12. Framebuffer and graphics implementation status

`crates/graphics` already had:

- Limine framebuffer validation;
- 32-bit RGB format and channel-mask checks;
- pitch and dimension validation;
- checked pixel offsets and clipping;
- pixels, horizontal and vertical lines, arbitrary lines, outlined and filled
  rectangles, outlined and filled circles;
- a 5x7 font, scaling, text measurement and centered text;
- guard-word host tests for out-of-region writes.

There are 106 graphics host tests. They pass with the workspace tests.

One correctness fix was made in `Display::from_limine`:

```rust
if response.is_null() {
    return Err(GraphicsError::MissingResponse);
}
```

The old code called `as_ref()` on the null pointer before checking the result.
`as_ref()` requires a non-null pointer, so the null-response test was exercising
undefined behaviour even though it usually passed. The test now covers the
defined rejection path.

The kernel creates the display after the CR3 switch. The normal QEMU boot
reports:

```text
[GRAPHICS] Framebuffer initialized.
[GRAPHICS] Resolution: 1024x768
[GRAPHICS] Pitch: 4096 bytes, 32 bits per pixel.
[GRAPHICS] NOVA screen rendered.
```

A QEMU screen dump was captured after that marker. The image is 1024x768 and
shows the blue accent bars, centered NOVA OS title, status rows and footer. The
sample pixels match the expected colors. It remains a firmware framebuffer:
there is no GPU driver, compositor or acceleration.

## 13. Files modified and why

| File | Why |
| --- | --- |
| `.gitattributes` | Correct Linker Script language classification. |
| `CHANGELOG.md` | Record this assignment's fixes and evidence. |
| `CONTRIBUTING.md` | State the Python 3.8 requirement. |
| `PROJECT-STATUS.md` | Add linker, tooling and graphics evidence. |
| `README.md` | Link linker documentation, update Python requirement and command generation. |
| `crates/graphics/src/lib.rs` | Reject a null Limine response before `as_ref`. |
| `documentation/LANGUAGES.md` | Regenerated tracked language summary. |
| `documentation/README.md` | Add the linker document to the index. |
| `documentation/development/CROSS-PLATFORM-TOOLING.md` | Record interpreter probing and the K4.4 CI result. |
| `documentation/development/DEVELOPMENT-WORKFLOW.md` | State Python 3.8 and link the linker document. |
| `documentation/development/LINKER-SCRIPT.md` | New: location, cause, correction, symbols and paging relationship. |
| `documentation/graphics/GRAPHICS-ARCHITECTURE.md` | Record current validation, tests and null fix. |
| `documentation/memory/KERNEL-VIRTUAL-LAYOUT.md` | Link the linker-script contract. |
| `scripts/core/environment.py` | Host-specific missing-tool guidance and required linker doc. |
| `scripts/core/verify.py` | Reject the broken linker attribute. |
| `scripts/nova` | Validate candidate Python interpreters before use. |
| `scripts/nova.ps1` | Same fallback on Windows without stopping on Store-alias stderr. |
| `documentation/reports/LINKER-BUILD-K4-GRAPHICS-VALIDATION-REPORT.md` | This report. |

`NOTICE` is also modified in the working tree, but was not part of this
assignment and was not edited here.

## 14. Tests executed and actual results

| Check | Result | Notes |
| --- | --- | --- |
| `cargo fmt --all -- --check` | PASS | Clean. |
| `cargo test --workspace` | PASS | 417 passed, 0 failed. |
| `cargo test -p nova-graphics` | PASS | 106 unit tests, 0 failed. |
| `nova check` | PASS | Host and freestanding workspaces. |
| Host Clippy, all targets, `-D warnings` | PASS | No warnings. |
| Freestanding Clippy, `-D warnings` | PASS | No warnings. |
| `nova env` | PASS | Tools, payloads and required files present. |
| `nova verify` | PASS | Includes the new linker-attribute check. |
| `nova languages --check` | PASS | Regenerated after adding this report. |
| `sh scripts/nova --help` | PASS | POSIX entry point. |
| `sh scripts/nova verify` | PASS | POSIX entry point end to end. |
| `scripts/nova.ps1 --help` | PASS | PowerShell entry point. |
| Normal ISO build | PASS | Candidate ISO 6,479,872 bytes. |
| Normal QEMU boot | PASS | 1024x768, IRQ and graphics markers. |
| Controlled exception build/boot | PASS | QEMU test passed. |
| Controlled page-fault build/boot | PASS | QEMU test passed. |
| `git diff --check` | PASS | No whitespace errors. |
| macOS full ISO build/boot | NOT RUN | No macOS host in this assignment. |
| Linux local build/boot | NOT RUN | Linux CI passed for `b8514ca`. |
| Physical hardware | NOT RUN | QEMU only. |

The normal ISO build result was `b676a09a682f13a0936f7cbd57fe3dc923a175a7ec3889e6b5568e4201a27c54`
for the candidate generated at 22:13 local time. The later exception and
page-fault builds used separate output folders and did not replace it.

## 15. QEMU evidence

Normal boot serial log:
`build/reports/qemu/boot-20261211-221334.log`

```text
[GRAPHICS] Framebuffer initialized.
[GRAPHICS] Resolution: 1024x768
[GRAPHICS] Pitch: 4096 bytes, 32 bits per pixel.
[GRAPHICS] NOVA screen rendered.
[IRQ] Local APIC timer ticks: 3
[IRQ] I/O APIC interrupts: 10
[IRQ] Spurious interrupts: 0
[IRQ] Controlled interrupt test passed.
[IRQ] Test sources masked; interrupts disabled.
```

Controlled exception boot:
`build/reports/qemu/boot-20261211-221512.log` — passed.

Controlled page-fault boot:
`build/reports/qemu/boot-20261211-221527.log` — passed.

Screen dump:
`build/reports/qemu/boot-screen-20261211-221402.png` (1024x768). The PPM and
PNG are local build reports and are ignored by Git. The image shows the boot
screen after the CR3 switch.

## 16. Known limitations

- QEMU is not physical hardware, and no physical machine was tested.
- The macOS CI job covers host checks only, not an ISO build or QEMU boot.
- This assignment did not run a native Linux host; the Linux evidence is CI
  from `b8514ca`.
- K4.4 has no general IRQ registration, no calibrated timer and no scheduler
  tick. Interrupts are disabled after the controlled test.
- The framebuffer is firmware-provided. There is no GPU driver, compositor,
  damage tracking, multiple-display handling or acceleration.
- The paging protections are validated by translation and layout checks, not
  by deliberately writing to a read-only page.
- The screen dump proves the current normal candidate's rendering. It does not
  prove every framebuffer format or every display mode.
- `NOTICE` has an unrelated working-tree edit and is not part of this change.

## 17. Remaining work

1. K4.5: a general IRQ registration and dispatch API with acknowledgement
   ownership.
2. Calibrate the local APIC timer and provide a scheduler-usable tick.
3. SMP startup and per-CPU interrupt state.
4. Replace the fixed heap with a general kernel allocator.
5. PCI ECAM, BAR management and a real driver framework.
6. GPU discovery and a display abstraction above the firmware framebuffer.
7. Physical-hardware boot and device validation.

## 18. Final Git working-tree status

No commit, push, merge or history rewrite was performed for this assignment.
The working tree contains only the linker, tooling, graphics, documentation and
report changes listed in section 13, plus the unrelated `NOTICE` edit.

Final state after staging and language regeneration:

| Item | Value |
| --- | --- |
| `HEAD` | `b8514ca` |
| Staged assignment files | 18 |
| Unstaged assignment files | 0 |
| Untracked assignment files | 0 |
| Unrelated unstaged file | `NOTICE` |
| Commit, push, merge or history rewrite | None |

The 18 staged files are the files in section 13 excluding `NOTICE`. The
language page and README block were regenerated after staging, and
`nova languages --check` passes.

[Back to top](#linker-build-k4-and-graphics-validation-report)
