# NOVA OS language documentation

This directory is the canonical per-language reference for NOVA OS. It explains
which programming, scripting, assembly and shader languages NOVA uses today,
which ones are under evaluation, and which ones are not adopted. The policy
rules and adoption gates remain in the
[language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md).

A rule in `.gitattributes` only records how GitHub Linguist classifies a file
type. It does **not** mean that NOVA supports or uses that language. Only the
status on each page describes adoption.

## Complete repository language inventory

GitHub's native language bar groups languages below 1% under "Other" and does
not show them by name. The root README therefore shows a generated NOVA panel
from `assets/badges/generated/languages.svg`. It reads the complete GitHub
Languages API byte counts through the existing badge system
(`core/badges.py`, `assets/badges/data.json`) and lists every detected language
with its exact byte count and percentage, including languages below 1%.
Percentages use one decimal place and round-half-up to match GitHub's display
precision; a positive value that rounds to 0.0% displays `<0.1%`, zero bytes
display `0%`, a zero total displays `unavailable`, and the exact bytes stay in
`data.json`. `.github/workflows/badges.yml` refreshes the panel on the daily
schedule and after validation runs for pushes to `main`; no percentage is
hardcoded.

The current tracked source inventory is detected as Rust, Python, PowerShell,
Shell and Linker Script; Linker Script is a build descriptor, not a programming
language. Rust inline/global assembly is part of Rust source; there are no
standalone assembly, C, C++ or shader source files. The vendored
Limine C source and Makefile, documentation, configuration, generated badge
SVGs and media data are excluded by `.gitattributes`; see
[`LANGUAGE-AND-TOOLCHAIN-PLAN.md`](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
for the adoption status of every language.

## Status vocabulary

| Status | Meaning |
| --- | --- |
| Implemented | Real source files or code exist in the repository and are used for current work. |
| Supported | Implemented and maintained within the current build and test scope. |
| Experimental | Implemented but not yet approved as a stable or complete capability. No language currently has this status. |
| Planned | Approved for a named future purpose after a documented gate. No future language currently has this status. |
| Under evaluation | Conditional interoperability option being considered only if a concrete technical requirement appears; not adopted. |
| Not adopted | Possible future option, but not current policy, dependency or integration. No compiler, runtime or build integration exists. |
| Classification only | Recognized in `.gitattributes` for repository statistics or future use; no component uses it. |

## Current languages

| Language | Page | Status | Role |
| --- | --- | --- | --- |
| Rust | [RUST.md](RUST.md) | Implemented and supported | Kernel, shared crates, user-space Terminal and host tests |
| x86-64 Assembly | [X86-64-ASSEMBLY.md](X86-64-ASSEMBLY.md) | Implemented and supported inside Rust inline/global assembly; standalone source not adopted | Low-level entry, interrupt, syscall and CPU operations |
| Python | [PYTHON.md](PYTHON.md) | Implemented and supported | Shared host tooling in `core/`, standard library only |
| PowerShell | [POWERSHELL.md](POWERSHELL.md) | Implemented and supported | Windows host scripts and entry points in `scripts/windows/` |
| Shell | [SHELL.md](SHELL.md) | Implemented and supported | POSIX host launchers and helper commands in `scripts/unix/` |

## Conditional and future languages

| Language | Page | Status | Possible role |
| --- | --- | --- | --- |
| C | [C.md](C.md) | Under evaluation | Conditional low-level interoperability and selected libraries |
| C++ | [CPP.md](CPP.md) | Under evaluation | Conditional libraries, graphics components or native components |
| C# | [CSHARP.md](CSHARP.md) | Not adopted | Future SDK, desktop utilities and applications |
| Go | [GO.md](GO.md) | Not adopted | Future host tools, networking utilities or standalone services |
| Kotlin | [KOTLIN.md](KOTLIN.md) | Not adopted | Future application ecosystem |
| Java | [JAVA.md](JAVA.md) | Not adopted | Future application ecosystem |
| JavaScript | [JAVASCRIPT.md](JAVASCRIPT.md) | Not adopted | Future applications or tooling |
| TypeScript | [TYPESCRIPT.md](TYPESCRIPT.md) | Not adopted | Future applications or tooling |
| Lua | [LUA.md](LUA.md) | Not adopted | Future optional sandboxed scripting |
| WebAssembly | [WEBASSEMBLY.md](WEBASSEMBLY.md) | Not adopted | Future portable sandboxed application or module target; research candidate |
| GLSL | [GLSL.md](GLSL.md) | Not adopted | Future OpenGL- or Vulkan-oriented shader source |
| HLSL | [HLSL.md](HLSL.md) | Not adopted | Future Direct3D-oriented shader source |
| WGSL | [WGSL.md](WGSL.md) | Not adopted | Future WebGPU shader source |

C and C++ are the only languages under evaluation. Each future language page
states clearly that no compiler, runtime, build integration or implementation
exists in the repository.

## Classification-only languages

These languages are recognized by `.gitattributes` for classification but are
not adopted and do not have separate pages:

| Language | Status | Reason |
| --- | --- | --- |
| ASL (ACPI Source Language) | Classification only; not adopted | No ASL source, compiler or ACPI table authoring workflow exists. NOVA reads firmware tables; AML is a compiled table format, not a language page. |
| Batchfile | Classification only; not adopted | No tracked `.bat` or `.cmd` files exist. Windows automation uses PowerShell and Python. |

Standalone assembly source formats (`.s`, `.S`, `.asm`, `.nasm`) are also
classification only. Current assembly is written inside Rust with `asm!` and
`global_asm!`; see [X86-64-ASSEMBLY.md](X86-64-ASSEMBLY.md).

## Formats that are not programming languages

The following are formats, build descriptors, intermediate representations or
data. They do not have language pages:

- Linker Script (`.ld`, `.lds`) — build descriptor; see
  [LINKER-SCRIPT.md](../development/LINKER-SCRIPT.md).
- Makefile — vendored Limine build input only; not a NOVA build language.
- TOML, JSON, JSON with Comments, YAML, INI — configuration and data.
- Markdown and reStructuredText — documentation and prose.
- SPIR-V — shader and GPU intermediate representation.
- AML — compiled ACPI table format.
- SVG, BDF — vector artwork and font data.
- CODEOWNERS, AUTHORS, NOTICE and similar metadata — repository prose or data.

## Keeping these pages accurate

Every language page covers the same fields: name, status, role, whether it is
required or optional, toolchain, build integration, runtime requirements,
interoperability, plugin integration where genuinely applicable, testing and
validation, current limitations, and what must happen before its status can be
upgraded. Update the relevant page whenever a language's implementation status
or policy changes, and keep
[LANGUAGE-AND-TOOLCHAIN-PLAN.md](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
consistent with this index.
