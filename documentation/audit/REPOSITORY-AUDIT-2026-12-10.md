# NOVA OS Repository Audit

**Date:** 2026-12-10
**Type:** Read-only audit. No source file, tool, boot payload, license or
build output was modified, moved or deleted to produce this report.
**Repository:** `Pandagamerteen08/NOVA-OS-Forge` (private)
**Audited commit:** `3eeb6a77de6d5c55ca6127be4c70a70816f92776`

> **Correction, 2026-12-10.** This report states that the graphics crate has
> 106 passing tests. That was true when it was written. A later run produced
> one failure in `tests::clips_line_crossing_boundaries`, which did not
> reproduce in 23 subsequent runs. Do not use this file alone as evidence that
> the suite is deterministic. See
> [`SUBSYSTEM-AUDIT-2026-12-10.md`](SUBSYSTEM-AUDIT-2026-12-10.md) section 1.

This is Phase 1 of the documentation alignment task. It records what exists,
what the documentation claims, and where the two disagree. Section 13 lists
the proposed documentation changes that require owner approval before any
edit is made.

---

## 1. Method

- Read every tracked Markdown, TOML, Rust and PowerShell file relevant to
  structure, claims and licensing.
- Queried the GitHub API for repository metadata, branches, commits and
  workflow runs.
- Computed SHA-256 checksums for `tools/` and for the protected C source.
- Ran `git status`, `git branch -vv`, `git remote -v`, `git rev-list --count`.
- Ran `git diff --check` (clean).
- Did **not** run builds, tests or the VM. This phase changes no code, so
  runtime results are not claimed.

---

## 2. Local repository state

| Item | Value |
| --- | --- |
| Branch | `main` |
| HEAD | `3eeb6a77de6d5c55ca6127be4c70a70816f92776` |
| Upstream | `origin/main` |
| Remotes | `origin` = `https://github.com/Pandagamerteen08/NOVA-OS-Forge.git` (fetch and push) |
| Divergence from `origin/main` | 0 ahead, 0 behind |
| Working tree | Clean |
| `git status --short --branch` | `## main...origin/main` |
| Local branches | `main` only |
| Remote branches | `origin/main`, `origin/HEAD -> origin/main` |
| Total commits | 26 |
| Tracked files | 100 |
| Untracked files | 0 |
| Ignored entries | 2109 (dominated by `target/`) |

`git diff --check` reports no whitespace errors.

### Commit history (most recent first)

```text
3eeb6a7 docs(graphics): document checked offsets, new primitives and kernel use
1747aa5 refactor(kernel): use graphics alignment helper and report geometry
e2fb0d6 feat(graphics): add checked offsets, character primitive and centred text
2a254f8 feat(graphics): harden framebuffer and expand rendering capabilities
2cdda6f refactor(tests): streamline test function formatting for improved readability
d865505 refactor(tests): move unit tests to a separate file for better organization
72d3be3 refactor(graphics): simplify color packing and drawing functions
3607bd0 feat(graphics): integrate nova-graphics module and update dependencies
9176b57 fix(build): repair script roles and verify the ISO boot path
bdec20b feat: add Limine boot files and OVMF firmware binaries
3a04f88 docs: add README for OVMF firmware files with usage instructions
549e245 Merge branch 'main' of https://github.com/Pandagamerteen08/NOVA-OS-Forge
168e02b Refactor code structure for improved readability and maintainability
c8f2e4a Delete tools/limine-binary directory
aaadce1 Refactor code structure for improved readability and maintainability
2d99664 Add the missing final newline to each Rust source file.
68100b8 first commit
```

The last 10 commits are conventional-commit style. Commits 3a04f88 and older
are not, and two are generic "Refactor code structure" messages. This is a
historical observation only; no history rewrite is proposed.

---

## 3. GitHub state

| Item | Value |
| --- | --- |
| Default branch | `main` (confirmed) |
| Branches on the remote | `main` only |
| Latest commit on `main` | `3eeb6a7` (2026-12-09T23:04:11Z) |
| Open issues / pull requests | 0 |
| Visibility | Private |
| `pushed_at` | 2026-12-09T23:06:44Z |
| Detected primary language | C (because `tools/limine/limine.c` is the largest source file) |
| Detected license | "Other" / NOASSERTION (see section 9) |

### CI workflows

One workflow: `.github/workflows/rust-check.yml`, "NOVA OS Rust Workspace
Check". It runs on `windows-latest` and executes:

1. `cargo check --workspace --exclude nova-kernel`
2. `cargo check --workspace --target x86_64-unknown-none`
3. `cargo fmt --all -- --check`
4. `cargo test --workspace --exclude nova-kernel`
5. `./scripts/Verify-Project.ps1`

Latest result: workflow run `48427204864`, commit `3eeb6a7`, conclusion
**success** (2026-12-09T23:07:35Z). Previous run `48409524481` at `2a254f8`
also succeeded. 23 runs in total.

### CI gaps (documentation only, not changed)

- Clippy is installed by the toolchain step but never run.
- The ISO build (`Build-NOVA.ps1`) and the QEMU boot test (`Test-NOVA.ps1`)
  are not run in CI, so the boot path has no continuous verification.
- Only `windows-latest` is tested.
- No dependency or license audit runs.

---

## 4. Full tracked file tree (100 files)

```text
.
├── .cargo/config.toml
├── .gitattributes
├── .github/workflows/rust-check.yml
├── .gitignore
├── .vscode/{extensions.json, settings.json, tasks.json}
├── Cargo.lock
├── Cargo.toml
├── LICENSE
├── LICENSES.md
├── PROJECT-STATUS.md
├── README.md
├── rust-toolchain.toml
├── rustfmt.toml
├── architecture/README.md
├── boot/limine/limine.conf
├── crates/
│   ├── audio/{Cargo.toml, src/lib.rs}                  (stub)
│   ├── boot-protocol/{Cargo.toml, src/lib.rs}          (167 lines, real)
│   ├── device-manager/{Cargo.toml, src/lib.rs}         (stub)
│   ├── drivers/{Cargo.toml, src/lib.rs}                (stub)
│   ├── filesystem/{Cargo.toml, src/lib.rs}             (stub)
│   ├── graphics/{Cargo.toml, README.md, src/lib.rs, src/tests.rs}
│   ├── hal/{Cargo.toml, src/lib.rs}                    (stub)
│   ├── input/{Cargo.toml, src/lib.rs}                  (stub)
│   ├── logging/{Cargo.toml, src/lib.rs}                (stub)
│   ├── memory/{Cargo.toml, src/lib.rs}                 (stub)
│   ├── networking/{Cargo.toml, src/lib.rs}             (stub)
│   ├── process/{Cargo.toml, src/lib.rs}                (stub)
│   ├── security/{Cargo.toml, src/lib.rs}               (stub)
│   ├── storage/{Cargo.toml, src/lib.rs}                (stub)
│   └── time/{Cargo.toml, src/lib.rs}                   (stub)
├── documentation/
│   ├── PROJECT-ROADMAP.md
│   ├── architecture/{DESIGN-PRINCIPLES.md, HARDWARE-ABSTRACTION.md}
│   ├── architectures/ARCHITECTURE-PORTS.md
│   ├── boot/BOOT-PLAN.md
│   ├── compatibility/COMPATIBILITY-PLAN.md
│   ├── desktop/DESKTOP-COMPONENTS.md
│   ├── development/DEVELOPMENT-WORKFLOW.md
│   ├── graphics/GRAPHICS-ARCHITECTURE.md
│   ├── hardware/HARDWARE-MATRIX.md
│   ├── performance/PERFORMANCE-PRINCIPLES.md
│   ├── security/SECURITY-BASELINE.md
│   ├── storage/{CAPACITY-REPORTING-SPEC.md, STORAGE-ARCHITECTURE.md}
│   └── testing/TESTING-STRATEGY.md
├── kernel/
│   ├── Cargo.toml
│   ├── linker.ld
│   └── src/{lib.rs, main.rs, serial.rs}
├── licenses/CC-BY-4.0.txt
├── scripts/
│   ├── Build-NOVA.ps1
│   ├── Check-Environment.ps1
│   ├── Check-Workspace.ps1
│   ├── Clean.ps1
│   ├── Format.ps1
│   ├── Run-NOVA-VM.ps1
│   ├── Test-NOVA.ps1
│   ├── Test.ps1
│   └── Verify-Project.ps1
├── tools/
│   ├── README.md
│   ├── limine/{3RDPARTY.md, BOOTAA64.EFI, BOOTIA32.EFI,
│   │           BOOTLOONGARCH64.EFI, BOOTRISCV64.EFI, BOOTX64.EFI,
│   │           LICENSE, Makefile, limine-bios-cd.bin, limine-bios-hdd.h,
│   │           limine-bios-pxe.bin, limine-bios.sys, limine-uefi-cd.bin,
│   │           limine.c, limine-tool-windows-x86/{COPYING.MinGW-w64-runtime.txt,
│   │           limine.exe}}
│   └── ovmf/{README.md, x64/{code.fd, shell.efi, vars.fd}}
```

### Line counts by type

| Type | Lines |
| --- | --- |
| Rust (`*.rs`) | 3141 |
| PowerShell (`*.ps1`) | 1458 |
| Markdown (`*.md`) | 2628 |

Most of the Rust line count is `crates/graphics` (1118 in `lib.rs`, 1392 in
`tests.rs`) plus the kernel (274 + 120 + 16).

---

## 5. Untracked, ignored and placeholder directories

`git ls-files --others --ignored --exclude-standard --directory` returns only:

- `.cloud-attachments/` (this conversation's attachment cache)
- `.freebuff/` (agent state)
- `build/` (local ISO output)
- `target/` (Cargo output)

All four are covered by `.gitignore` except the first two, which are covered
by `/.freebuff` and are not part of the project.

### Placeholder directories on the local disk

These directories exist locally but contain **zero tracked files**. Git does
not store empty directories, so a fresh clone does not contain them at all:

```text
applications  assets      audio       benchmarks  compatibility
configuration desktop     drivers     engines     examples
formats       graphics    input       installer   networking
recovery      runtime     sdk         storage     system
tests         third-party
```

The root `README.md` "Repository structure" section presents many of these as
existing project structure. This is contradiction C1 in section 8.

`build/known-good/Cargo.toml` also exists locally inside the untracked build
directory. It is a stray artifact of an earlier build and is not tracked.

---

## 6. Protected paths

### Protected C source

Exactly one C source file exists in the repository. The protected file is:

| Path | Role | SHA-256 | Git status |
| --- | --- | --- | --- |
| `tools/limine/limine.c` | Upstream Limine bootloader utility source, tracked as a project tool input | `069ccb6d22f712cf522e6200d15727fdd4e0fb469857c3f0915f7635d62da785` | Clean, last changed in `9176b57` |

`tools/limine/limine-bios-hdd.h` is its only C header:

| Path | SHA-256 |
| --- | --- |
| `tools/limine/limine-bios-hdd.h` | `bc9d83d53baf9d1021f2107c5b143e4e5d0b151a5db4a821568e501392ba4bea` |

No other `.c`, `.cc`, `.cpp`, `.h`, `.asm`, `.s` or `.S` file is tracked or
present. The identity of the protected file is therefore unambiguous: it is
`tools/limine/limine.c`. It is also inside the protected `tools/` tree, so it
is protected twice over.

### Protected tools and boot assets (21 files)

| SHA-256 | Path |
| --- | --- |
| `66f48ab8c1ab2e49aa67efae7267c0b8a80203da08fba74cf52e77849e4bdd6e` | `tools/README.md` |
| `5e5417b2443825e455b64b1a14a88b41573d04bdb7b49e8ad412be936974e920` | `tools/limine/3RDPARTY.md` |
| `daede28eb2d98b51855679860c75f87bcfce7b40374381900c0c30584619d591` | `tools/limine/BOOTAA64.EFI` |
| `f140a4b605fced122a60cca2cd588daec21968a18d063455e4e45cc471af5026` | `tools/limine/BOOTIA32.EFI` |
| `40528b4a7a8cb1749b97bdcc00958c87a8fa0fc828ef07f96e53d8db17743879` | `tools/limine/BOOTLOONGARCH64.EFI` |
| `cb209dc0bd226fbc40d2e0cdc2e37351e498d653a4b11335d6c1d3bdb4f46f1f` | `tools/limine/BOOTRISCV64.EFI` |
| `fd626947031dda41f0c2f972c17d0efa8d703a4ca8098dbf10b9af55da564c68` | `tools/limine/BOOTX64.EFI` |
| `f174b8ff78f6f8982a1fc992668f8486eb8cf598f6938923c22e9bb50f8338a8` | `tools/limine/LICENSE` |
| `bf65c6e9e26c9ec7a0e07054ad3cf7206e394cc12871f438c8b8b0e088a57ae2` | `tools/limine/Makefile` |
| `785bc222d47afb9e5b0927d2bc33969926761f46cadd31a0a5119a4a25127c19` | `tools/limine/limine-bios-cd.bin` |
| `bc9d83d53baf9d1021f2107c5b143e4e5d0b151a5db4a821568e501392ba4bea` | `tools/limine/limine-bios-hdd.h` |
| `a46136690c1178a2b8b57d0a21e82df590b6c7ebb42bc4755bb168d554472d6f` | `tools/limine/limine-bios-pxe.bin` |
| `8a7007618388d8a5330dbc456f880b16942d43f3b6704b3421004476b76bb58f` | `tools/limine/limine-bios.sys` |
| `1db8da07b436c68833c0673ffee3d9fcb2526047f3820b81661865dfedc79a1f` | `tools/limine/limine-tool-windows-x86/COPYING.MinGW-w64-runtime.txt` |
| `9d060101c179b93b60dc3a986e7ccc848c2f2f273ba7c9b548e287daa8f460ae` | `tools/limine/limine-tool-windows-x86/limine.exe` |
| `f0dbf2ecc6796650c387df85bd66acb9c6ac60393fff7b8ba8ca899b9ee1876e` | `tools/limine/limine-uefi-cd.bin` |
| `069ccb6d22f712cf522e6200d15727fdd4e0fb469857c3f0915f7635d62da785` | `tools/limine/limine.c` |
| `4efc95fc44633c0ea49d2ee5ff71672b35b1b165a75a4a37ed15b4516533fe41` | `tools/ovmf/README.md` |
| `f891b100aecb131adff4c8504cd39cab07b709efeea9be415feb1864a408b2d5` | `tools/ovmf/x64/code.fd` |
| `045c497402920ae83c8f5f501b48debdeefe2c051c0b778c87b8168b9708f083` | `tools/ovmf/x64/shell.efi` |
| `5d2ac383371b408398accee7ec27c8c09ea5b74a0de0ceea6513388b15be5d1e` | `tools/ovmf/x64/vars.fd` |

`git status --porcelain -- tools` is empty. No protected path differs from
HEAD.

---

## 7. Workspace and subsystem maturity

`Cargo.toml` declares 16 members. Package names, actual content and honest
maturity:

| Member | Package | Lines | State |
| --- | --- | --- | --- |
| `kernel` | `nova-kernel` | 410 | Real. Boots, renders boot screen, reports geometry on COM1, halts. |
| `crates/boot-protocol` | `nova-boot-protocol` | 167 | Real. Limine base/framebuffer request and response types. |
| `crates/graphics` | `nova-graphics` | 2510 (incl. tests) | Real. Validated framebuffer, primitives, 5x7 text, 106 tests. |
| `crates/audio` | `nova-audio` | 4 | Stub. `MODULE_NAME` constant only. |
| `crates/device-manager` | `nova-device-manager` | 4 | Stub. |
| `crates/drivers` | `nova-drivers` | 4 | Stub. |
| `crates/filesystem` | `nova-filesystem` | 4 | Stub. |
| `crates/hal` | `nova-hal` | 4 | Stub. |
| `crates/input` | `nova-input` | 4 | Stub. |
| `crates/logging` | `nova-logging` | 4 | Stub. |
| `crates/memory` | `nova-memory` | 4 | Stub. |
| `crates/networking` | `nova-networking` | 4 | Stub. |
| `crates/process` | `nova-process` | 4 | Stub. |
| `crates/security` | `nova-security` | 4 | Stub. |
| `crates/storage` | `nova-storage` | 4 | Stub. |
| `crates/time` | `nova-time` | 4 | Stub. |

Every stub is `#![no_std]` with one `pub const MODULE_NAME`. They compile, so
they are valid workspace members, but they implement nothing.

Verified vs planned, at this commit:

| Capability | State |
| --- | --- |
| UEFI + Limine boot to kernel entry | Implemented, boots in QEMU (last verified 2026-12-09) |
| COM1 serial diagnostics | Implemented |
| Limine framebuffer drawing | Implemented, screenshot-verified |
| Software primitives and 5x7 text | Implemented, 106 unit tests |
| Memory management, paging, interrupts | Not implemented |
| Drivers, PCI enumeration, storage, filesystem | Not implemented |
| Process, scheduler, syscalls | Not implemented |
| Networking, audio, input | Not implemented |
| Desktop, installer, recovery, SDK | Not implemented |
| Physical hardware support | Not implemented |
| Additional CPU architectures | Not implemented |

---

## 8. Documentation contradictions

Each item gives the claim, the evidence, and the proposal. Nothing is changed
in Phase 1.

**C1. README presents directories that a clone does not contain.**
`README.md` "Repository structure" lists `applications/`, `desktop/`,
`drivers/`, `storage/`, `graphics/`, `system/`, `compatibility/`,
`installer/`, `recovery/`, `tests/` and `architecture/` as structure. Only
`architecture/` has a tracked file. The other directories exist only on this
machine as empty folders. A contributor who clones the repository sees none
of them.
Proposal: either mark them as planned directories, or add a one-line note
that they are reserved and not present until work starts. Do not create empty
directories just to satisfy the text.

**C2. README describes two operating modes.**
`README.md` "Operating modes" defines "Core Mode: headless, server,
maintenance, and recovery-oriented" and "Desktop Mode: graphical shell". The
approved direction is one everyday operating mode, with recovery, installer,
diagnostics and developer tools described as specialized environments or
utilities.
Proposal: replace the section with the one-mode model and list the
specialized environments separately. Keep the old text only in a clearly
labelled history note if wanted.

**C3. README and other docs name applications as final.**
`README.md` and `documentation/desktop/DESKTOP-COMPONENTS.md` and
`documentation/PROJECT-ROADMAP.md` use "NOVA Explorer", "NOVA Task Monitor"
and "NOVA Taskbar" as though they were settled names. The approved direction
is independent names without a mandatory NOVA prefix, and the names are not
settled.
Proposal: call them working examples, for example "file manager (working
name: NOVA Explorer)". Do not invent replacement names.

**C4. Rust-first language policy.**
`README.md` says "The project is Rust-first. Rust is the preferred
implementation language where it is technically appropriate."
`documentation/architecture/DESIGN-PRINCIPLES.md` says "Rust is the default
implementation language for kernel and system code where it is technically
suitable." The approved policy is language-neutral: choose languages by
suitability, with no quotas. Rust stays the current kernel choice.
Proposal: state that the language is chosen per component, that Rust is the
current kernel language, and that no language has a quota or a privileged
status.

**C5. Configuration formats listed as programming languages.**
`README.md` "Languages" mixes Rust, Assembly, C, C++, C#, GLSL, Python with
"TOML and JSON". TOML and JSON are data/configuration formats. CFG is not
mentioned at all.
Proposal: split into "Programming languages" and "Configuration and data
formats", and add CFG if the project will use it.

**C6. Historical claim about ignored firmware.**
`documentation/boot/BOOT-PLAN.md` states "The required OVMF and Limine
firmware binaries are intentionally ignored by Git, so a fresh clone must
obtain them before image assembly can work." `tools/ovmf/README.md` states
"Firmware binaries are ignored by Git."
Both are false. `.gitignore` deliberately does not ignore `*.efi`, `*.fd` or
`*.bin`, `tools/README.md` explains that they are tracked project inputs, and
`scripts/Verify-Project.ps1` fails the build if those patterns appear.
Proposal: correct both files to say the payloads are tracked.

**C7. Roadmap places graphics after memory and interrupts.**
`documentation/PROJECT-ROADMAP.md` puts "Phase 5: Display and graphics" after
"Phase 2: Kernel foundations" and "Phase 3: Device and storage". In reality
the framebuffer path (Phase 5 items 1 and 3) is already implemented and is
the only subsystem past scaffolding besides boot. The roadmap is therefore
not a record of work done.
Proposal: keep the roadmap as forward-looking phases, but add a short
"completed" marker or a status column so it does not read as "nothing after
Phase 1 exists".

**C8. Duplicate architecture-port documents.**
`architecture/README.md`, `documentation/architectures/ARCHITECTURE-PORTS.md`
and part of `documentation/architecture/DESIGN-PRINCIPLES.md` all describe
architecture portability. `documentation/architecture/HARDWARE-ABSTRACTION.md`
overlaps `documentation/architecture/DESIGN-PRINCIPLES.md` section 3.
Proposal: nominate one canonical document per topic and reduce the others to
short pointers. Do not delete without approval.

**C9. Hardware and feature claims.**
`README.md` "Graphics direction" lists Vulkan, OpenGL, OpenGL ES, OpenCL,
GLSL and SPIR-V as "Planned technologies". The document does qualify that a
graphics API is not operational merely because headers exist, and the
hardware matrix says it is a template. This is acceptable but easy to misread
from the README alone, because the list appears before any statement that no
GPU driver exists.
Proposal: add one explicit sentence before the list: no GPU driver, no
acceleration, no Vulkan/OpenGL backend exists; firmware framebuffer only.

**C10. GitHub license detection fails.**
`LICENSE` begins with `<!-- markdownlint-disable MD029 MD038 -->` before the
GPL title. GitHub reports `license: Other / NOASSERTION` for the repository.
`LICENSES.md` and `Cargo.toml` both say `GPL-3.0-or-later`.
Proposal: leave the legal text alone, and note that machine detection is
wrong because of the leading HTML comment. Changing this is a licensing edit
and needs owner approval.

**C11. No third-party software inventory.**
The task asks for a third-party inventory. Today the only inventory is
`tools/limine/3RDPARTY.md`, which covers Limine's own bundled components.
The OVMF/EDK II firmware payloads have no license text or version manifest in
the repository, only a link to the release page.
Proposal: create `third-party/INVENTORY.md` listing every tracked non-NOVA
file, its origin, version, license and redistribution duty. This is a new
document and does not change any license.

**C12. `PROJECT-STATUS.md` is accurate but incomplete.**
It correctly records what is not implemented. It does not record the CI
gaps, the 13 stub crates, or that `build/known-good/` is local only. It is
the most honest document in the repository and should stay the single status
source of truth.
Proposal: extend it rather than duplicate it.

**C13. Section title mismatch in graphics README claim.**
`PROJECT-STATUS.md` says the graphics crate has "validated initialization,
pixel, rectangle, line, circle, character and 5x7 text primitives, checked
offset arithmetic, and centred text support". This matches
`crates/graphics/src/lib.rs`. No action.

---

## 9. Licensing inventory (no changes proposed)

| Item | License evidence | Note |
| --- | --- | --- |
| NOVA kernel, crates, scripts | `LICENSES.md`, `Cargo.toml` `license = "GPL-3.0-or-later"`, `LICENSE` | Full GPL-3.0 text present, with a leading HTML comment |
| NOVA documentation | `LICENSES.md`, `licenses/CC-BY-4.0.txt` | Full CC BY 4.0 text present |
| `tools/limine/*` | `tools/limine/LICENSE` (BSD-2-Clause text, Mintsuki and contributors), `tools/limine/3RDPARTY.md` (per-component SPDX notes) | Upstream, unmodified |
| `tools/limine/limine-tool-windows-x86/limine.exe` | `COPYING.MinGW-w64-runtime.txt` | MinGW-w64 runtime exception text |
| `tools/ovmf/x64/*` | No license file in the repository | Gap. EDK II is BSD-2-Clause per the referenced release, but nothing in the repo states it |
| Source files | No SPDX identifiers anywhere | `grep SPDX` over `*.rs` and `*.toml` returns nothing |

Redistribution duties that apply today:

- GPL-3.0-or-later for NOVA code: source must accompany distributed binaries.
- CC BY 4.0 for docs: attribution required.
- BSD-2-Clause for Limine: keep copyright notice and disclaimer, including in
  binary distributions. This means a redistributed ISO must carry the Limine
  notice and `3RDPARTY.md`.
- EDK II/OVMF: BSD-2-Clause style per the upstream release; the repository
  should record it before any distributed image ships.

No license, copyright, trademark or SPDX text is changed by this audit.

---

## 10. Build and CI dependency map

### Scripts and the paths they require

| Script | Purpose (from its own header) | Required paths |
| --- | --- | --- |
| `Check-Environment.ps1` | Check host tools and payloads, changes nothing | `boot/limine/limine.conf`, `tools/limine/BOOTX64.EFI`, `tools/limine/limine-uefi-cd.bin`, `tools/ovmf/x64/{code.fd, vars.fd}`, `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml`, `rustfmt.toml`, `.cargo/config.toml`, `kernel/…`, `crates/boot-protocol/…`, `scripts/{Build,Test}-NOVA.ps1`; tools `cargo`, `rustc`, `rustup`, `xorriso`, `qemu-system-x86_64`; target `x86_64-unknown-none` |
| `Check-Workspace.ps1` | Two `cargo check` runs | Workspace only |
| `Build-NOVA.ps1` | Build kernel, stage ISO, validate ISO9660 and El Torito, promote candidate | `Cargo.toml`, `Cargo.lock`, `kernel/{Cargo.toml, linker.ld, src/main.rs}`, `boot/limine/limine.conf`, `tools/limine/{BOOTX64.EFI, limine-uefi-cd.bin}`; `xorriso`; target `x86_64-unknown-none`; writes `build/candidate/*` |
| `Test-NOVA.ps1` | Boot candidate in QEMU with OVMF, check three serial markers | `tools/ovmf/x64/{code.fd, vars.fd}`, `build/candidate/nova-os-uefi-candidate.iso`; `qemu-system-x86_64`; markers `NOVA OS`, `Kernel entry point reached.`, `NOVA kernel is alive.` |
| `Run-NOVA-VM.ps1` | Interactive graphical VM | Same ISO and firmware; hard-coded QEMU path `C:\Program Files\qemu\qemu-system-x86_64.exe` |
| `Test.ps1` | `cargo test --workspace` | Workspace only |
| `Format.ps1` | `cargo fmt --all -- --check` or `-Fix` | Workspace only |
| `Clean.ps1` | Delete disposable staging only | `build/` staging, `target/` with `-IncludeTarget` |
| `Verify-Project.ps1` | Structure, lowercase directory names, task references, `.gitignore` payload rules | 37 named files under `kernel/`, `crates/`, `boot/`, `tools/`, `scripts/`, `documentation/` |

Control flow worth recording:

- `Verify-Project.ps1` fails if any directory below the root contains an
  uppercase letter. Any new documentation directory must therefore be
  lowercase, which the proposed layout respects.
- `Verify-Project.ps1` requires `documentation/storage/STORAGE-ARCHITECTURE.md`
  and `documentation/hardware/HARDWARE-MATRIX.md` to stay at those exact
  paths. Do not move them.
- `Build-NOVA.ps1` never deletes the previous candidate or the known-good ISO
  on failure.
- `Test-NOVA.ps1` copies `vars.fd` to a temporary file per run and never
  writes the tracked template.

### Local (untracked) build output present

```text
build/candidate/nova-os-uefi-candidate.iso
build/candidate/nova-os-uefi-candidate.iso.sha256
build/candidate/nova-os-uefi-previous.iso
build/known-good/nova-os-uefi-working.iso
build/known-good/Cargo.toml            (stray)
build/nova-os-uefi.iso
build/ovmf-vars.fd
build/reports/initial-inventory.txt
build/reports/latest-build.txt
```

These are preserved. Nothing was deleted or overwritten.

---

## 11. `.gitignore` audit

Correct and deliberate:

- `/target/` and `**/target/` ignore Cargo output.
- `/build/` ignores local ISO candidates and reports.
- `/.freebuff` ignores agent state.
- The comment block explicitly explains why `*.efi`, `*.fd` and `*.bin` are
  **not** ignored, and `Verify-Project.ps1` enforces that rule.

Gaps, none urgent:

- No rule ignores `*.orig`, `*.rej`, or `*.log` outside `build/` beyond the
  generic `*.log`. The generic `*.log` rule could hide an intentionally
  committed log file.
- `.vscode/` is tracked except `.vscode/.browse.VC.db`.
- No rule ignores `Desktop.ini` explicitly, but `Thumbs.db` and similar OS
  metadata are covered.

No change proposed.

---

## 12. Files that look duplicate, obsolete or otherwise suspicious

Recorded for the owner. **Nothing was changed.**

| Path | Observation |
| --- | --- |
| `documentation/architectures/ARCHITECTURE-PORTS.md` | Duplicates `architecture/README.md` and part of `DESIGN-PRINCIPLES.md`. The plural directory name `architectures` exists only for this one file, next to the singular `architecture/`. |
| `documentation/architecture/HARDWARE-ABSTRACTION.md` | Overlaps `DESIGN-PRINCIPLES.md` section 3 and the planned master architecture document. |
| `documentation/desktop/DESKTOP-COMPONENTS.md` | Duplicates the README's "Planned desktop components" section almost word for word. |
| `documentation/PROJECT-ROADMAP.md` | Duplicates phase content that a master architecture and roadmap document would own. |
| `tools/limine/limine.c`, `Makefile`, `BOOTAA64/IA32/LOONGARCH64/RISCV64.EFI` | Tracked Limine source and other-architecture payloads. Only `BOOTX64.EFI`, `limine-uefi-cd.bin` and `limine.exe` are used. Kept because `tools/` is protected and the source is the licence-compliant form of the binary. Do not remove. |
| `build/known-good/Cargo.toml` | Stray file inside an untracked build folder. Harmless. |
| `.cloud-attachments/` | Conversation attachment cache, ignored. Not project content. |

No tracked file appears to be generated output. No tracked file is empty.

---

## 13. Proposed documentation layout

### Recommendation: keep `documentation/`, do not create `docs/`

`documentation/` already exists, is lowercase, is referenced by
`Verify-Project.ps1`, and matches the repository naming convention
(`UPPERCASE-HYPHEN.md`). Creating a second root named `docs/` would split
links and duplicate the canonical location. Two competing roots is the exact
problem the task asks to avoid.

### Proposed tree (additions only)

```text
documentation/
├── MASTER-ARCHITECTURE-AND-ROADMAP.md      new, canonical architecture
├── PROJECT-ROADMAP.md                      kept, reduced to a pointer
├── audit/
│   └── REPOSITORY-AUDIT-2026-12-10.md      this report
├── architecture/
│   ├── DESIGN-PRINCIPLES.md                kept
│   └── HARDWARE-ABSTRACTION.md             kept, reduced to a pointer
├── architectures/ARCHITECTURE-PORTS.md     kept, reduced to a pointer
├── boot/BOOT-PLAN.md                       kept, corrected
├── compatibility/COMPATIBILITY-PLAN.md     kept
├── desktop/DESKTOP-COMPONENTS.md           kept, names marked as working
├── development/
│   ├── DEVELOPMENT-WORKFLOW.md             kept
│   ├── NOVA-OS-PROJECT-DECISIONS.md        new, decision record
│   └── REPOSITORY-AND-ENGINEERING-STANDARDS.md   new
├── engineering/                            not created (see note)
├── graphics/GRAPHICS-ARCHITECTURE.md       kept
├── hardware/
│   ├── HARDWARE-MATRIX.md                  kept, required path
│   └── NOVA-OS-HARDWARE-AND-DRIVER-RESEARCH.md   new
├── performance/PERFORMANCE-PRINCIPLES.md   kept
├── security/SECURITY-BASELINE.md           kept
├── storage/…                               kept
└── testing/TESTING-STRATEGY.md             kept
```

Note on `documentation/engineering/`: the task's suggested tree has both
`engineering/` and `development/`. The repository already uses
`development/`. One standards document fits in `development/`, and a second
near-empty directory adds no value. If the owner prefers the two-directory
split, `engineering/` can be added later; nothing depends on it.

Note on file names: the owner's master documents use title case
(`NOVA-OS-Master-Architecture-and-Roadmap.md`). This repository uses upper
case (`PROJECT-ROADMAP.md`). The proposal keeps the repository convention and
drops the redundant `NOVA-OS-` prefix from the path, because the directory
already says NOVA.

### What stays outside the repository

The owner-facing personal guide stays outside the repository unless the owner
asks to commit it. This report does not create it.

---

## 14. Proposed move map

No move is required. Every proposed change is an edit in place or a new
file. This is deliberate: the repository has one branch, no CI branch
protection, and 100 tracked files, so a reorganization would add risk without
benefit.

| # | Before | After | Reason | Risk | Approval |
| --- | --- | --- | --- | --- | --- |
| 1 | (none) | `documentation/MASTER-ARCHITECTURE-AND-ROADMAP.md` | Single canonical architecture and roadmap | None | Phase 2 |
| 2 | (none) | `documentation/development/REPOSITORY-AND-ENGINEERING-STANDARDS.md` | Canonical repository rules | None | Phase 2 |
| 3 | (none) | `documentation/development/NOVA-OS-PROJECT-DECISIONS.md` | Record of owner decisions | None | Phase 2 |
| 4 | (none) | `documentation/hardware/NOVA-OS-HARDWARE-AND-DRIVER-RESEARCH.md` | Driver research deliverable | None | Phase 2 |
| 5 | (none) | `third-party/INVENTORY.md` | Third-party licence inventory | Low: new untracked dir at root; `first-party` naming convention check applies (lowercase, fine) | Phase 2 |
| 6 | (none) | `documentation/audit/REPOSITORY-AUDIT-2026-12-10.md` | This report | None | Phase 1, done |
| 7 | `README.md` | `README.md` (edited) | Fix C1-C5, C9 | Low: links and anchors change | Phase 2 |
| 8 | `documentation/boot/BOOT-PLAN.md` | same path (edited) | Fix C6 | None | Phase 2 |
| 9 | `tools/ovmf/README.md` | same path (edited) | Fix C6 | **Blocked**: `tools/` is protected. Needs an explicit exception. | Owner only |
| 10 | `documentation/PROJECT-ROADMAP.md` | same path, reduced to pointer | Fix C8 | Low: content moves to the master document | Phase 2 |
| 11 | `documentation/architectures/ARCHITECTURE-PORTS.md` | same path, reduced to pointer | Fix C8 | Low | Phase 2 |
| 12 | `documentation/architecture/HARDWARE-ABSTRACTION.md` | same path, reduced to pointer | Fix C8 | Low | Phase 2 |
| 13 | `documentation/desktop/DESKTOP-COMPONENTS.md` | same path, names marked working | Fix C3 | None | Phase 2 |
| 14 | `LICENSE` | unchanged | C10 is a machine-detection issue, not a legal defect | n/a | Not proposed |

Item 9 is the only conflict with the preservation rules: `tools/README.md` is
protected, and `tools/ovmf/README.md` sits inside the protected `tools/`
tree. The audit recommends leaving `tools/ovmf/README.md` untouched and
correcting the false statement where it is repeated in
`documentation/boot/BOOT-PLAN.md`, plus in `tools/README.md` only if the
owner grants an explicit exception.

No `git mv`, no rename, no deletion, no licence edit is proposed.

---

## 15. Phase 2 scope, for approval

If approved, Phase 2 is documentation only:

1. Correct the README contradictions C1-C5 and C9.
2. Add the four canonical documents in section 14, items 1-5.
3. Reduce the three duplicate documents to pointers (C8), keeping their
   history in Git.
4. Correct the false "ignored by Git" statement in `BOOT-PLAN.md` (C6).
5. Add the third-party inventory (C11).
6. Extend `PROJECT-STATUS.md` with the stub-crate and CI-gap facts (C12).
7. Re-run `git diff --check`, `scripts/Verify-Project.ps1` and a Markdown
   link check.
8. Leave `tools/`, `kernel/`, `crates/`, `scripts/`, `LICENSE`,
   `licenses/` and all build output unchanged.

Not in Phase 2: source restructuring, file moves, branch creation, deletion,
license changes, CI changes, new code.

---

## 16. What this audit could not verify

- **Master documents not supplied.** The task refers to owner-prepared
  `NOVA-OS-Master-Architecture-and-Roadmap.md` and
  `NOVA-OS-Repository-and-Engineering-Standards.md`. Neither is in this
  workspace. Phase 2 documents are therefore drafted from the decisions in
  the task text, not merged from the owner's copies.
- **No physical hardware test.** Only QEMU is verified.
- **No GPU research beyond public documentation.** No NVIDIA contact, no
  driver work, no firmware download.
- **No CI re-run.** The audit reads the recorded run result, it does not
  trigger a new one.
- **No license legal review.** The inventory records what the files say. It
  is not legal advice.
- **Memory map / framebuffer address validity** cannot be proven from user
  space; that remains a kernel-runtime property.
