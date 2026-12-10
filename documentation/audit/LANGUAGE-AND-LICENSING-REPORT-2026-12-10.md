# NOVA OS Language Strategy, Language Statistics and Licensing Report

**Date:** 2026-12-10
**Audited commit:** `aa9147c`. Final documentation commit: `9e492e6` on
`main`. Only documentation changed between the two.
**Type:** Audit and proposal. No language, licence or dependency was changed.

---

## Part 1 - Language strategy

### 1.1 The decision already on record, and one conflict

`documentation/development/NOVA-OS-PROJECT-DECISIONS.md` records:

- **D-010:** language is chosen per component by technical suitability; there
  are no language quotas.
- **D-011:** Rust is the current kernel and crate language.

This audit brief says "Rust should be the primary implementation language where
practical" and "Rust as the primary language wherever technically practical."

**Conflict.** Those two statements agree about the present and differ about the
future. D-010 forbids a privileged status; the brief asks for primary status.

**Recommendation, approved and applied on 2026-12-10.** The blended sentence
is now in decision D-010, the README, the design principles and the master
architecture document: "Rust is the primary implementation language by
current practice. Every component's language is justified on its own merits.
No language is mandated by quota." This is a wording change; the direction did
not change. Decision **A-1** is resolved.

### 1.2 Layer-by-layer recommendation

| Layer | Primary | Allowed with a reason | Not allowed |
| --- | --- | --- | --- |
| Kernel core | Rust `no_std` | Assembly for entry, CPU state, exception stubs, context switch | Managed runtimes, C++ exceptions, heap-dependent libraries |
| Architecture ports | Rust + Assembly | C for vendor or firmware glue | Anything requiring a hosted environment |
| HAL | Rust | Assembly for privileged instructions | Policy code |
| Drivers, NOVA-authored | Rust | C or C++ when a device vendor's reference code is in that language | Interpreted languages |
| Drivers, third-party ports | The vendor's language | C for Linux-derived code that is actually portable | Rewriting working vendor code into Rust for appearance |
| Graphics core | Rust | GLSL and SPIR-V for shaders, later | Java, C# in the kernel path |
| Compositor and window manager | Rust | Rust only, realistically | Scripting in the compositor hot path |
| Desktop shell | Rust | Declarative UI description (own format or TOML) | HTML/CSS as the primary UI technology |
| Native applications | Rust first | C and C++ through a stable C ABI; C# through a managed runtime; Lua for extensions | Direct kernel access from any of these |
| Scripting and automation | Lua (planned) | Python for host tooling; JavaScript/TypeScript only through an engine, later | Scripts in kernel space |
| Data and configuration | TOML, JSON, CFG | YAML if a tool forces it; XML only for a compatibility need; SQL for a future database engine | Treating any of these as programming languages |
| Build and host tooling | PowerShell on Windows | Rust or Python for cross-platform scripts later | - |

### 1.3 Details that matter

**C and C++ are not eliminated.** They are the languages of the hardware
ecosystem. If an NVIDIA, AMD or Intel driver is ever ported, it will be C. The
right response is a narrow C ABI at the driver boundary, not a rewrite.

**C# is a user-space option.** It needs a runtime, a garbage collector and a
sandbox first. It is never a kernel language. This matches D-014.

**Lua is the best first scripting option.** It is small, embeddable, has no
global state by default and is well understood. It still belongs in user
space, behind a permission boundary.

**GLSL and SPIR-V are only meaningful after a graphics backend exists.**
Writing shader source now would be decoration.

**HTML/CSS and JavaScript/TypeScript** belong to a web engine, not to the
desktop shell. If NOVA ships a browser (Chromium first, per D-049), those
languages arrive with it.

**SQL** belongs to a database engine if one is ever built. It is not relevant
to the kernel, the desktop or the application format.

### 1.4 C source files: classification

There are exactly two C-family files in the repository.

| Path | Classification | Reason |
| --- | --- | --- |
| `tools/limine/limine.c` | Third-party code; bootloader or external dependency | Upstream Limine 12.11.3 utility source, BSD-2-Clause, unmodified, protected |
| `tools/limine/limine-bios-hdd.h` | Third-party code; bootloader or external dependency | Upstream Limine header, unmodified, protected |

- Original NOVA OS C implementations: **none**.
- Generated C code: **none**.
- Compatibility or low-level integration C code: **none**.
- Potentially obsolete C code: **none**.

Therefore: **there is no NOVA-authored C code that could be rewritten in
Rust.** The 64% C figure in GitHub's statistics is entirely upstream bootloader
source. Rewriting it is not proposed, would break the protected-path rule, and
would not improve the operating system.

---

## Part 2 - GitHub language statistics

### 2.1 Measured bytes

Measured with `git ls-files` plus `wc -c` at commit `aa9147c`:

| Extension | Bytes | Notes |
| --- | --- | --- |
| `.md` | 238,301 | Prose |
| `.h` | 164,984 | C header, upstream Limine |
| `.exe` | 97,792 | Binary |
| `.rs` | 91,197 | NOVA Rust |
| `.c` | 69,094 | Upstream Limine |
| `.ps1` | 47,244 | NOVA PowerShell |
| `.fd` | 4,194,304 | OVMF firmware binary |
| `.EFI`, `.efi` | 2,773,792 | Limine binaries |
| `.bin` | 3,200,389 | Limine boot images |
| `.sys` | 355,628 | Limine BIOS binary |
| `.txt`, `.json`, `.toml`, `.yml`, `.ld`, `.conf`, `.lock` | ~60,000 combined | Config and licence text |

### 2.2 Why GitHub reports about 64% C

GitHub uses Linguist, which classifies by file extension and content and
**excludes documentation, binary data and vendored code only when it is told
to**. By default:

- `limine.c` and `limine-bios-hdd.h` are counted as C. Together they are
  234,078 bytes of C-family source.
- `*.md` files are usually shown as "Markdown" or folded into "Other", not as
  source.
- Binary payloads (`.fd`, `.EFI`, `.bin`, `.sys`, `.exe`) are treated as data
  and skipped.
- `.ld` (linker script), `.conf`, `.lock`, `.gitignore` and `.gitattributes`
  have no language, and can land in the **Other** bucket.

Counting only code files:

| Language | Bytes | Share of code |
| --- | --- | --- |
| C (`.c` + `.h`) | 234,078 | 62.8% |
| Rust (`.rs`) | 91,197 | 24.5% |
| PowerShell (`.ps1`) | 47,244 | 12.7% |
| **Total** | **372,519** | **100%** |

That reproduces the historical observation of roughly 64% C and 22.7% Rust
within rounding and drift. The figures are **not** a measure of NOVA's own
code. They are a measure of an upstream bootloader that happens to be tracked.

Counting only NOVA-authored code (Rust plus PowerShell, no third-party files):

| Language | Share |
| --- | --- |
| Rust | 65.9% |
| PowerShell | 34.1% |

### 2.3 What "Other" contains

"Other" is not one language. On this repository it aggregates:

1. Files with no Linguist mapping: `.fd`, `.EFI`, `.bin`, `.sys`, `.exe`,
   `.ld`, `.conf`, `.lock`, `.sha256`, `.gitignore`, `.gitattributes`,
   `LICENSE`, `Makefile`.
2. Small shares that fall below the display threshold.
3. Documentation and configuration, depending on Linguist's current rules.

The only reliable way to see GitHub's own exact numbers is the repository
`languages` API endpoint, which needs an authenticated request. The local
measurement above is the reproducible substitute.

### 2.4 Proposed correction, needing approval

Add to `.gitattributes`:

```gitattributes
tools/** linguist-vendored
documentation/** linguist-documentation
third-party/** linguist-documentation
*.md linguist-documentation
```

Effect: upstream Limine source and the OVMF binaries stop dominating the bar,
and the bar shows NOVA-authored code. Expected result: about 66% Rust and 34%
PowerShell, with C limited to any future NOVA-authored C file.

**This is a statistics change, not an implementation change.** It does not
delete or hide a source file, and it does not change a single byte of content.
It is proposed, not applied. See decision **A-3**.

Deliberate non-goal: this is not done to make Rust look larger. It is done so
the number describes NOVA's work rather than a tracked dependency. If the owner
prefers the raw figure, the rule should stay unchanged.

---

## Part 3 - Licensing audit

### 3.1 Current declarations

| Location | Statement |
| --- | --- |
| `LICENSE` | Full GNU GPL version 3 text, preceded by `<!-- markdownlint-disable MD029 MD038 -->` |
| `LICENSES.md` | NOVA software: GPL-3.0-or-later. NOVA docs: CC BY 4.0. Copyright (C) 2026 Pandagamerteen08 |
| `Cargo.toml` `[workspace.package]` | `license = "GPL-3.0-or-later"` |
| Every crate `Cargo.toml` | `license.workspace = true` |
| `licenses/CC-BY-4.0.txt` | Full CC BY 4.0 deed |
| `README.md` licensing section | GPL-3.0-or-later software, CC BY 4.0 docs, third-party notices retained |
| `third-party/INVENTORY.md` | Per-component licences and duties |

### 3.2 Do the declarations agree?

| Question | Answer |
| --- | --- |
| Does `LICENSES.md` match `Cargo.toml`? | Yes: GPL-3.0-or-later |
| Does every crate inherit the workspace licence? | Yes: all 16 declare `license.workspace = true` |
| Is the GPL text complete? | Yes, GPL-3.0 with the "how to apply" appendix |
| Is the CC BY text complete? | Yes |
| Are SPDX identifiers present in source files? | **No.** `grep SPDX` over `*.rs` and `*.toml` returns nothing |
| Does GitHub detect the licence? | **No.** It reports "Other" / NOASSERTION |

### 3.3 Why GitHub reports "Other"

`LICENSE` begins with an HTML comment before the title. GitHub's licence
detector matches on the first lines. The legal text is intact and the
declaration is unambiguous in `Cargo.toml` and `LICENSES.md`.

This is a metadata defect, not a legal one. Two possible fixes:

1. Remove the leading comment. This edits the licence file. **Needs approval.**
2. Leave it and note the mismatch. No risk to the project's own rights.

Recommendation: leave it for now. It affects a badge, not the licence.

### 3.4 Third-party compatibility

| Component | Licence | Compatible with a GPL-3.0-or-later project? |
| --- | --- | --- |
| Limine payloads and source | BSD-2-Clause | Yes. Permissive, notice required |
| MinGW-w64 runtime notice | Permissive runtime exception | Yes. Notice must travel with `limine.exe` |
| OVMF / EDK II firmware | Not stated in the repository. Upstream EDK II is BSD-2-Clause-Patent | Very likely yes, but **unverified in this repository** |
| CC BY 4.0 documentation | Attribution | Separate from the code licence. No conflict |

Nothing in the repository is currently licensed incompatibly.

### 3.5 Attribution and notice obligations that appear missing

| # | Gap | Risk |
| --- | --- | --- |
| L-1 | No EDK II licence text or version manifest in the repository | A redistributed image would carry firmware with no notice |
| L-2 | No SPDX headers in NOVA source files | Low today; grows with contributors and reuse |
| L-3 | `LICENSES.md` gives a copyright line but no per-file notice | Low for a single-author project |
| L-4 | A redistributed ISO does not include the Limine notice or `3RDPARTY.md` inside the image | BSD-2 requires the notice in binary redistribution |
| L-5 | No AUTHORS or NOTICE file | Optional |

L-4 is the most concrete: the ISO staging step copies Limine binaries but no
licence text. Whether "the documentation and other materials provided with the
distribution" covers a repository README is a legal question, not an
engineering one. Recommendation: copy `tools/limine/LICENSE` and
`3RDPARTY.md` into the ISO staging area before any public image is published.
That is a build-script change and needs approval.

### 3.6 The GPU question, recorded and not decided

The project licence is GPL-3.0-or-later. NVIDIA's open kernel modules are
per-file MIT, dual MIT/GPLv2 for the linked Linux module, with GSP firmware
under the driver EULA.

- MIT portions can be combined with GPL-3.0 code.
- GPLv2-only portions cannot be combined with GPL-3.0 code; the combination is
  incompatible in the usual reading.
- The dual-licence wording is tied to a **Linux** kernel module, so it does not
  automatically settle what a NOVA module would be.

This is a legal question for counsel before any vendor code is copied. It is
recorded as **A-4** and is not decided in this audit. No vendor code is
present, so nothing is currently at risk.

### 3.7 Licence summary for the owner

- Nothing needs to change for the project to be legally coherent today.
- Two optional improvements: EDK II notice (L-1) and licence files inside a
  distributed image (L-4).
- One metadata oddity: GitHub cannot detect the licence (section 3.3).
- Do not change the licence text or the workspace declaration without an
  explicit decision; both are currently consistent.

---

## Part 4 - Decisions this report needs

| ID | Decision | Recommended answer |
| --- | --- | --- |
| A-1 | Language policy wording | **Resolved.** Blended sentence applied to D-010, README, design principles and master document |
| A-3 | Exclude `tools/`, `documentation/` and `third-party/` from GitHub language statistics | Yes, so the figure describes NOVA's code |
| A-4 | Add the EDK II licence text and a firmware version manifest | Yes, before any public image |
| L-6 | Copy licence notices into the ISO staging directory | Yes, before any public image |
| L-7 | Add SPDX headers to NOVA source files | Later, when a second contributor joins |
| L-8 | Remove the comment from the top of `LICENSE` | No. It only affects a badge |

None of these was applied. Each changes a file outside this audit's
documentation-only scope.
