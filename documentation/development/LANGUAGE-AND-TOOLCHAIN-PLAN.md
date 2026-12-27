# NOVA OS Language and Toolchain Plan

**Status:** Working language policy and staged adoption plan
**Last updated:** 2026-12-21

## 1. Purpose

This document defines which languages and formats NOVA uses now, which ones its
intended architecture may need later, and the conditions for introducing them.
The goal is not to maximize the number of languages. Every additional language
adds compiler, build, debugging, ABI, security, licensing and maintenance costs.

Each language has a dedicated page under
[documentation/languages/](../languages/README.md). The
[language documentation index](../languages/README.md) defines the status
vocabulary, links every page and lists formats that are not languages. This
document remains the policy summary and adoption-gate reference.

A classification in `.gitattributes` records how a file type is counted by
GitHub. It does not mean that NOVA uses the language. Only the status labels in
this document and on the language pages describe adoption.

## 2. Status vocabulary

| Status | Meaning |
| --- | --- |
| Implemented and supported | Real source or code exists in the repository and is maintained within the current build and test scope. |
| Experimental | Implemented but not yet approved as stable or complete. No language currently has this status. |
| Planned | Approved for a named future purpose, after its gate is met. No future language currently has this status. |
| Under evaluation | Conditional interoperability option being considered only if a concrete technical requirement appears; not adopted. |
| Not adopted | Possible in principle, but not current policy, dependency or integration. No compiler, runtime or build integration exists. |
| Classification only | The file type is recognized for repository statistics or future use. No component uses it. |

The kernel language set today is **Rust and x86-64 assembly**. PowerShell,
Python and shell are host tooling. C and C++ are under evaluation. All other
entries are not adopted or classification only.

## 3. Current kernel languages

### 3.1 Rust

Rust is the primary kernel implementation language. Its expected roles are:

- Kernel logic and core subsystems.
- Memory management, including the K3.1 paging model and its tests.
- CPU and architecture abstractions.
- Drivers and hardware interfaces.
- System services.
- Native system libraries.
- Future native applications and developer tools where appropriate.
- Unit and integration tests.
- Macros and other supporting Rust code.

| Language | Current role | Status |
| --- | --- | --- |
| [Rust](../languages/RUST.md) | Kernel and implemented Rust crates | Implemented and supported |

The existing `*.rs` rule covers every Rust module. Do not create artificial
extensions for ordinary modules, generated code or test files.

Rust is used in two build contexts:

- Host tests and tooling, with the standard test harness.
- The freestanding `x86_64-unknown-none` kernel, with `no_std` where required.

The kernel must not depend on a managed runtime. Unsafe Rust stays small and
documented, especially around privileged instructions and raw pointers.

### 3.2 x86-64 assembly

**Status:** Implemented and supported as inline and global assembly inside Rust;
standalone assembly source is classification only and not adopted. See
[x86-64 Assembly](../languages/X86-64-ASSEMBLY.md).

x86-64 assembly is the architecture-specific companion to Rust. Its roles are:

- Boot and CPU entry.
- Exception and interrupt entry and return.
- Context switching.
- Architecture-specific register access or control instructions.
- Small routines where compiler output cannot meet a documented requirement.

There are three forms, and they are not interchangeable in the build:

| Form | Use today | Notes |
| --- | --- | --- |
| Rust `asm!` | Yes | Inline assembly inside a Rust function. The compiler handles register and clobber constraints. |
| Rust `global_asm!` | Yes | A global assembly block in a Rust source file. Useful for entry stubs that a normal function body cannot express. |
| Standalone assembly source | No | A separate file assembled by the build. Add only when a concrete requirement exists. |

The assembler and syntax are selected by the build system and target, not by the
file extension. A `.s` file is not automatically GNU syntax in every toolchain,
and an `.asm` file is not automatically NASM.

Do not add NASM or another standalone assembler unless a concrete source or
toolchain requirement calls for it. Rust's compiler toolchain already supports
inline and global assembly.

### 3.3 Assembly formats for current and future architectures

NOVA is x86-64 today. A future AArch64 or RISC-V port needs its own boot,
exception, timer and memory code, and it may need assembly in a different
syntax. These formats are documented so a future port does not misclassify its
source:

| Format | Typical convention | Status | Notes |
| --- | --- | --- | --- |
| `.s` | GNU assembler source | Classification only | No C preprocessor. Common for AArch64 and RISC-V GNU source. |
| `.S` | GNU assembler source with preprocessing | Classification only | Allows C macros and includes. Case matters on case-sensitive hosts. |
| `.asm` | NASM-style or vendor source | Classification only | The extension alone does not prove NASM. |
| `.nasm` | NASM source | Classification only | Still requires the build to select NASM. |
| `.inc` | Shared include text | Not classified | Used by assembly, Pascal and other languages. Leave it unclassified unless a precise rule is safe. |

AArch64 GNU assembly uses X0-X30, SP and XZR/WZR, with directives such as
`.arch`, `.section` and `.type` and instructions such as `bl` and `ret`.
RISC-V GNU assembly uses x0-x31 with ABI register names, `.option arch`,
`.section` and `call`. Neither is source-compatible with x86-64 or with the
other. Do not share raw assembly across ports; share the Rust interface. A port
must document its assembler, flags, syntax and ABI before it adds source.
Directory names or file-extension rules do not constitute architecture
support.

## 4. Current host tooling languages

| Language | Current role | Status |
| --- | --- | --- |
| [PowerShell](../languages/POWERSHELL.md) | Windows build, test, environment and verification scripts, plus the Windows entry point | Implemented and supported |
| [Python](../languages/PYTHON.md) | Shared host tooling in `core`; standard library only | Implemented and supported |
| [Shell](../languages/SHELL.md) | POSIX entry points such as `scripts/unix/nova.sh` and CI helper commands | Implemented and supported |
| Batchfile | Small Windows command wrappers where a `.cmd` or `.bat` file is required | Classification only; not adopted |

Python is not a kernel dependency and must not become one. It stays optional
host automation. PowerShell remains the primary Windows workflow.

### 4.1 Python growth control

The owner directive of 2026-12-21 (D-122) keeps Python growth as small as
reasonably possible without unnecessary rewrites. Current GitHub Languages API
data (queried 2026-12-21, 7,973,504 counted bytes) is Rust 89.87% (7,165,975
bytes), Python 9.57% (762,690 bytes), Linker Script 0.38% (30,628 bytes),
PowerShell 0.12% (9,518 bytes) and Shell 0.06% (4,693 bytes). This is a dated
snapshot; `assets/badges/data.json` and the existing badge workflow stay the
live source.

- Prefer Rust, existing Rust tooling and existing crates for new functionality.
  Put new filesystem image builders, checkers and host format tools in Rust
  `devtools/` or crates, not Python.
- Keep PowerShell as the Windows host entry point and Shell as the POSIX host
  entry point. They stay thin wrappers over the shared CLI; do not duplicate
  implementations across Python, PowerShell and Shell.
- Retain existing Python build, boot-test, runtime-acceptance, badge and unit
test tooling. Do not rewrite it merely to change a percentage.
- Do not turn Python into an OS runtime dependency or add an interpreter to the
  image, Terminal or user space.
- Do not change `.gitattributes`, file names or classifications to improve
  percentages.

## 5. Systems and interoperability languages

| Language | Possible role | Gate before adoption | Status |
| --- | --- | --- | --- |
| [C](../languages/C.md) | Firmware interfaces, low-level interoperability, selected libraries and third-party components | A real reuse or interface need, ABI review and licence review | Under evaluation |
| [C++](../languages/CPP.md) | Selected libraries, graphics components, vendor integrations or native applications | A demonstrated need, a restricted runtime policy, ABI and licence review | Under evaluation |

C and C++ are optional interoperability choices under evaluation. Neither is a
required foundation for the current kernel, and no NOVA C or C++ code exists
today. A compiler being installed does not make the language a project
dependency.

Before linking C or C++ into the kernel:

1. Identify the concrete component and why Rust is not the best fit.
2. Select and pin a freestanding-capable compiler.
3. Document target flags, ABI, symbol naming and link behaviour.
4. Use narrow C ABI boundaries and `#[repr(C)]` data layouts.
5. Do not allow C++ exceptions or language unwinding across the kernel boundary.
6. Avoid hidden global constructors, TLS, implicit runtime dependencies and unowned allocation.
7. Define allocator and error-handling interfaces explicitly.
8. Review licences and redistribution obligations.
9. Add QEMU tests and symbol/link checks.
10. Keep third-party code and notices recorded in `third-party/INVENTORY.md`.

The repository's vendored Limine source contains C. That does not mean NOVA
compiles or owns it for the kernel. Protected third-party code is excluded from
GitHub language statistics and must not be counted as a NOVA language
integration.

## 6. Future application and runtime languages

| Language | Possible role | Gate before adoption | Status |
| --- | --- | --- | --- |
| [C#](../languages/CSHARP.md) | SDK, desktop utilities, developer tools and applications | A stable user-space process model, a runtime decision and a UI/toolkit decision | Not adopted |
| [Go](../languages/GO.md) | Host-side tools, networking utilities or selected standalone services | A concrete tool or service that Rust or Python does not serve well | Not adopted |
| [Kotlin](../languages/KOTLIN.md) | Future application ecosystem | A JVM or native runtime, system APIs and a process isolation model | Not adopted |
| [Java](../languages/JAVA.md) | Future application ecosystem | A JVM runtime, system APIs and a process isolation model | Not adopted |
| [JavaScript](../languages/JAVASCRIPT.md) | Future applications or tooling | A JavaScript engine, process isolation and host APIs | Not adopted |
| [TypeScript](../languages/TYPESCRIPT.md) | Future applications or tooling | A JavaScript toolchain and runtime, plus process isolation | Not adopted |
| [Lua](../languages/LUA.md) | Optional sandboxed scripting | An allocator, host API, sandbox and user-space boundary | Not adopted |
| [WebAssembly](../languages/WEBASSEMBLY.md) | Portable sandboxed application or module target; research candidate | Memory limits, execution fuel, a host ABI and a runtime | Not adopted |

These languages are product-layer possibilities. They do not belong in the
immediate kernel milestone sequence. None of them has a compiler, runtime,
build integration or implementation in the repository today. Adding a language
must not imply rewriting the kernel in it: the kernel, system APIs, user-space
runtime and applications are separate layers.

### 6.1 Separate related project: Lumel

[Lumel](https://github.com/Next-Step-Studios-Official/Lumel) is a separate
programming-language project under active development. The NOVA OS owner
develops it with AI assistance in a separate project conversation. Lumel is
not part of NOVA OS and is not NOVA Terminal's built-in command language.
NOVA OS has no Lumel compiler, runtime, build dependency or integration today,
and none should be assumed. Future NOVA OS compatibility or integration may be
evaluated after the Lumel project is sufficiently mature; the NOVA OS team
should revisit compatibility at that point.

## 7. Graphics and shader languages

| Language or format | Possible role | Gate before adoption | Status |
| --- | --- | --- | --- |
| [GLSL](../languages/GLSL.md) | Shader source for OpenGL- or Vulkan-oriented backends | A shader-capable GPU backend, compiler and API decision | Not adopted |
| [HLSL](../languages/HLSL.md) | High Level Shading Language, commonly used with Direct3D and usable in other graphics toolchains | A graphics backend that selects it, plus a compiler and runtime | Not adopted |
| [WGSL](../languages/WGSL.md) | WebGPU shader language, potentially relevant to portable graphics tooling | A WebGPU or portable graphics decision | Not adopted |
| SPIR-V | Shader and GPU intermediate representation | A shader compiler pipeline and runtime that consumes it | Not adopted; format, not a language page |

DirectX is a graphics and multimedia API and technology family. It is **not a
programming language**. Direct3D is its graphics API. HLSL is a shader language
commonly used with Direct3D. DirectX SDKs, headers, libraries and tools are
separate toolchain components and are not installed or promised here.

NOVA's graphics architecture is vendor-neutral. NVIDIA, AMD and Intel support
must not depend on one proprietary graphics API. The firmware framebuffer
remains the initial display path and fallback, and it must keep working even
when native GPU work begins.

Do not install or introduce shader compilers, DirectX SDK dependencies, GPU
drivers or graphics APIs as part of a documentation task.

## 8. Firmware and platform description languages

ASL means **ACPI Source Language**. It is a human-readable language for
describing ACPI tables. AML means **ACPI Machine Language**: the compiled table
format that firmware supplies to the operating system.

| Format or language | Role | Status |
| --- | --- | --- |
| ASL (`.asl`, `.dsl`) | Human-readable ACPI source | Classification only; not adopted |
| AML | Compiled ACPI tables consumed at runtime | Compiled table format; DSDT validation implemented, AML not interpreted |

ASL is not CPU assembly. A `.dsl` file is not a device-tree source merely
because the extension is similar to other platform descriptions. ASL is listed
as classification only in the [language index](../languages/README.md); it has no
dedicated language page because NOVA does not adopt it for authoring.

NOVA consumes firmware-provided ACPI tables and validates tables such as the
FADT, MCFG and DSDT. It does not yet interpret AML or assume that it must author
ACPI tables by hand, and it does not ship an ASL compiler. Authoring ASL becomes
relevant only if NOVA must supply or override platform tables, and that needs
its own reviewed milestone.

Firmware table formats, platform description source and CPU instruction
languages stay in separate categories. Do not treat one as evidence for another.

## 9. Configuration, build and intermediate formats

These are not programming languages:

| Format | Use | Status |
| --- | --- | --- |
| TOML | Cargo, Rust toolchain and project configuration | Present |
| JSON | Machine-readable data, editor configuration and CI input | Present |
| YAML | CI workflow configuration | Present |
| Linker script | Kernel link layout | Present; build descriptor |
| Limine configuration | Bootloader configuration | Present |
| Makefile | Vendored Limine build file; not a NOVA build system | Present, excluded from counts |
| INI-style files | Editor and tool configuration | Present |
| Markdown | Documentation | Present |
| reStructuredText | Possible future documentation | Classification only |

Use one format per job where possible. Any format parsed in the kernel needs
strict size limits, validation and tests.

## 9.1 Complete repository language display

GitHub's native language bar groups languages below 1% under "Other". The
root README shows `assets/badges/generated/languages.svg`, rendered by the
existing badge tool from the complete GitHub Languages API byte counts. It
lists every detected language with exact bytes and percentage, including
PowerShell, Shell and Linker Script below 1%. Percentages use one decimal
place with round-half-up formatting that matches GitHub's display precision;
positive values that round to 0.0% show `<0.1%`, zero bytes show `0%`, and a
zero total shows `unavailable`, while exact bytes stay in
`assets/badges/data.json`. `.github/workflows/badges.yml` refreshes it with the
other badges; no totals or percentages are maintained by hand. The panel is a
reporting aid, not an adoption claim; use the tables in this plan and the
[language index](../languages/README.md) for status.

## 10. Classification and adoption are different

`.gitattributes` classifies file types. The table below states what each
classification means in policy terms:

| Classification | Adoption |
| --- | --- |
| Rust, x86-64 assembly, PowerShell, Python, Shell | Implemented and supported |
| C, C++ | Under evaluation (conditional interoperability; not adopted) |
| C#, Go, Kotlin, Java, JavaScript, TypeScript, Lua, WebAssembly | Future application or tooling, not adopted |
| GLSL, HLSL, WGSL | Future graphics, not adopted |
| SPIR-V | Not adopted; intermediate representation format, not a language page |
| ASL, Batchfile | Classification only; not adopted |
| TOML, JSON, YAML, linker script, Limine configuration, Markdown | Present project formats |
| `.inc` | Deliberately unclassified because the extension is ambiguous |

Do not add a language, extension or placeholder source file merely to change
GitHub's language statistics.

## 11. Adoption sequence

| Stage | Work | Status |
| --- | --- | --- |
| L0 | Maintain a read-only toolchain inventory | Existing |
| L1 | Complete K2 CPU and exception foundation using Rust and assembly | Complete and QEMU-verified |
| L2 | Implement K1 physical memory and K3.1 paging foundations in Rust | Complete; K1 and K3.1 validated |
| L2.1 | Implement K3.2 read-only page-table walking and translation in Rust | Implemented read-only; live diagnostic QEMU-verified |
| L2.2 | Implement K3.3 page-table ownership, allocation, mapping and unmapping in Rust | Complete and QEMU-verified (K3.3) |
| L2.3 | Implement K3.4 kernel virtual address space, protection boundaries and heap in Rust | Complete and QEMU-verified (K3.4) |
| L3 | ACPI and PCI discovery in Rust, including AML table consumption | ACPI/PCI and table discovery implemented and QEMU-verified; AML interpretation not implemented |
| L4 | Native driver/resource framework in Rust | Partially implemented (bounded QEMU `edu` driver, MSI/DMA, ATA PIO read/write/flush, PS/2 keyboard and mouse, xHCI USB HID, HDA audio, VirtIO-net, e1000e runtime fallback not acceptance-covered, and resource claims); general dynamic driver framework and D-144 storage drivers remain future |
| L5 | Evaluate a C or C++ integration only if a real driver or library requires it | Under evaluation (conditional; not adopted) |
| L6 | Evaluate shader tooling when a GPU backend is justified | Not adopted; later (requires approved GPU backend) |
| L7 | Evaluate application runtimes after user space and ABI exist | Not adopted; long-term (requires approved runtime) |

The previous proposal to make a C function-link test the next language
milestone remains withdrawn. It is not a prerequisite for memory management,
paging or PCI discovery.

## 12. Toolchain rules

- Keep the current Rust toolchain as the kernel compiler.
- Keep Cargo as the Rust workspace build system.
- Keep PowerShell and the shared Python tooling for the host workflow.
- Do not install a C/C++ compiler, managed runtime, standalone assembler,
  shader compiler or ACPI authoring toolchain without a concrete milestone and
  owner approval.
- Pin versions for any new compiler or dependency.
- Record exact target flags and reproducible build steps.
- Review every third-party dependency and its licence before adoption.
- Keep third-party code out of NOVA language-statistics claims.

## 13. Decision summary

**Approved working direction:** Rust and x86-64 assembly for the current kernel;
PowerShell and Python for host tooling; shell for POSIX entry points.

**Under evaluation:** C and C++ are conditional interoperability options only;
no NOVA C or C++ code or compiler integration exists today.

**Not currently required:** C#, Go, Kotlin, Java, JavaScript, TypeScript, Lua,
WebAssembly, GLSL, HLSL, WGSL, SPIR-V or ASL as kernel languages. ASL, Batchfile
and standalone assembly source formats are classification only; SPIR-V is an
intermediate representation, not a source language page.

**Future flexibility:** C and C++ interoperability, additional application
languages, shader languages and platform-description work remain possible when
a subsystem justifies them. No broad language ecosystem is promised before NOVA
has a stable user-space ABI, runtime model and application architecture.

[Back to top](#nova-os-language-and-toolchain-plan)
