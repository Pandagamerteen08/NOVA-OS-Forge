# NOVA OS Language and Toolchain Support Plan

**Status:** Proposal for owner review. Nothing here is approved unless section 20
says so. No code, runtime, compiler or dependency is added by this document.
**Written:** 2026-12-10. **Revised:** 2026-12-10, after owner review.
**Measured against:** `main` at `ee8c680`, and the development machine described
in section 6.
**Related:** [`ROADMAP.md`](../../ROADMAP.md),
[`../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md`](../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md),
[`../audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md`](../audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md),
[`REPOSITORY-AND-ENGINEERING-STANDARDS.md`](REPOSITORY-AND-ENGINEERING-STANDARDS.md),
[`NOVA-OS-PROJECT-DECISIONS.md`](NOVA-OS-PROJECT-DECISIONS.md).

> The owner's catalogue file
> `NOVA-OS-Programming-Languages-and-Configuration-Formats-Catalog.md` was not
> present in the workspace. This plan covers every language and format named in
> the assignment. Send the catalogue and section 8 can be checked against it
> line by line.

## 1. Purpose and scope

NOVA OS has one working language: Rust, in a freestanding kernel. It has one
working host language: PowerShell. It has no user space at all.

The owner wants broader language support without adding complexity before the
system can carry it. This document answers two questions:

> Which language can be added at which stage, and what must exist first?
> Which language is suitable for which job, without a quota or a favourite?

It does not promise a language because its compiler runs on Windows. A compiler
on the development machine proves nothing about the operating system.

File formats, document compatibility and media codecs are a separate but related
subject. They are planned in
[`../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md`](../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md).
This document covers programming languages, configuration and data formats, and
the build toolchain only.

## 2. Status: recommendation or decision

Every statement in this document is one of three things:

| Kind | Meaning |
| --- | --- |
| Fact | Measured on this machine or read from the repository. Has a command behind it. |
| Recommendation | An engineering proposal. Needs owner approval before work starts. |
| Open decision | Cannot be answered well yet, or needs legal or technical study. |

Section 20 lists the decisions. A recommendation never becomes a decision just
because it appears in a table.

The project already has settled decisions that this plan must respect:

- No mandated primary language and no language quotas (decision A-1, resolved).
- Licences are not changed without owner approval.
- The protected Limine C source is not modified.
- Kernel changes need approval and a milestone.

## 3. Support levels

A language is "supported" at one of four levels. The levels are strict. A
language never skips a level.

| Level | Name | Proof needed |
| --- | --- | --- |
| L-A | Host tool | The tool runs on the development machine and produces an artefact used by the build or the test scripts. |
| L-B | Freestanding object | The compiler produces correct code for `x86_64-unknown-none`: no libc, no OS calls, no red zone, kernel code model. The object links with `rust-lld` and the NOVA linker script. |
| L-C | In-kernel code | The object is linked into `nova-kernel`, called across a defined ABI, and the QEMU boot test still passes with a new serial marker. |
| L-D | NOVA process | The code runs as a separate process under NOVA: ELF loading, address space, syscalls, and a runtime or interpreter. |

Today NOVA reaches L-C for Rust only. It reaches L-A for Rust and PowerShell.
Everything else is L-B at best, and most languages are not even that.

Assembly is the exception in one sense: inline assembly already runs in the
kernel through `core::arch::asm!` (`cli`, `hlt`, `out`). That is Rust with
assembly inside it, not a separate assembler file.

## 4. Method and evidence

Every status below comes from a command that was run, not from a folder name.

| Check | Command | Result |
| --- | --- | --- |
| Language inventory | `git ls-files` by extension, `wc -c` | section 5 |
| Rust toolchain | `rustc -V`, `cargo -V`, `rustup toolchain list`, `rustup target list --installed`, `rustup component list --installed` | section 6 |
| Host compilers | `scripts/Report-Toolchains.ps1` and `command -v` for cl, gcc, clang, nasm, ld, go, lua, zig, swift, dotnet, java, python, node | section 6 |
| MSVC toolset | direct search under `Microsoft Visual Studio/*/*/VC` | section 6 |
| Kernel constraints | `grep` for `global_allocator`, `alloc::`, `syscall`, `cr3`, `pgtable`, `gdt`, `idt` | section 7 |
| External crates | `grep -c 'source = "registry' Cargo.lock` | 0 |
| Kernel link | `.cargo/config.toml`, `kernel/linker.ld` | higher half, custom script |
| Formats in use | `git ls-files` for toml, json, yml, conf, ld, Makefile | section 10 |

## 5. Language inventory

Measured at `aa9147c`. Only documentation changed since then.

| Language | Files | Bytes | Where | Level |
| --- | --- | --- | --- | --- |
| Rust | 19 | 91,197 | `kernel/`, `crates/*/src/` | L-C |
| C | 1 | 69,094 | `tools/limine/limine.c`, protected | third-party, not built by NOVA |
| C header | 1 | 164,984 | `tools/limine/limine-bios-hdd.h` | not compiled |
| PowerShell | 9 | 47,244 | `scripts/*.ps1` | L-A |
| Markdown | 34 | 238,301 | repository documentation | not code |
| TOML | 20 | - | Cargo, toolchain, cargo config | data |
| JSON | 3 | - | `.vscode/*.json` | data |
| YAML | 1 | - | `.github/workflows/rust-check.yml` | data |
| Limine config | 1 | - | `boot/limine/limine.conf` | data |
| Linker script | 1 | - | `kernel/linker.ld` | build input |
| Makefile | 1 | - | `tools/limine/Makefile`, third-party | not used by NOVA |
| Assembly | 0 files | - | inline `asm!` in `kernel/src/main.rs` | L-C, inline only |

Facts that follow:

- NOVA-authored code is Rust and PowerShell only.
- All C in the repository is the Limine bootloader release. NOVA does not
  compile it, and it is protected.
- No C++, C#, Java, Go, JavaScript, Lua or Python is tracked.
- There is no `.S`, `.asm` or `.s` file.
- The workspace has zero external Rust crates.

## 6. Toolchain inventory

Measured with `scripts/Report-Toolchains.ps1` and direct commands.

| Tool | State | Version | Notes |
| --- | --- | --- | --- |
| `rustc`, `cargo` | ready | 1.100.1 | toolchain `stable-x86_64-pc-windows-msvc` |
| `rustup` | ready | 1.29.3 | manages targets and components |
| Rust target `x86_64-unknown-none` | ready | std component installed | `core`, `alloc`, `compiler_builtins` present |
| Rust components | ready | rustfmt, clippy, rust-src, llvm-tools | Clippy is not run in CI |
| `rust-lld` | ready | LLD 23.1.5 | bare-metal targets link with it |
| LLVM utilities | ready | with `llvm-tools` | `llvm-ar`, `llvm-objcopy`, `llvm-nm`, `llvm-objdump`, `llc` |
| `clang`, `gcc`, `zig` | **missing** | - | no C or C++ front end on PATH |
| `nasm`, `ld`, `ld.lld`, `lld-link` | **missing** | - | no external assembler or standalone linker |
| MSVC `cl.exe`, `link.exe` | installed, **not on PATH** | 19.52.37029 | VS 18 Community; needs a Developer PowerShell |
| MSBuild | installed, not on PATH | VS 18 | same |
| Windows SDK | ready | 10.0.26100.0 | older SDKs also present |
| Python | ready | 3.14.10 | no Python in the repository |
| Node.js, npm | ready | 26.12.1, 11.20.0 | no JavaScript in the repository |
| .NET SDK | ready | 10.0.404 and 11.0.100 | no .NET code in the repository |
| JDK | ready | 17.0.21 (Adoptium) | no Java code in the repository |
| CMake | ready | 4.5.1 | not used by NOVA |
| Git | ready | 2.56.0 | |
| xorriso | ready | MSYS2 | found by the build script fallback path |
| QEMU x86_64 | ready | 11.1.0 | found by the test script fallback path |
| Go, Lua, Swift, Kotlin, Ruby, PHP, Deno, make, ninja | **missing** | - | not installed |

How to read this table:

- A ready interpreter or SDK is a *host* tool. It says nothing about NOVA.
- MSVC can build Windows programs. It cannot make freestanding kernel objects,
  and its runtime libraries must not enter a NOVA image.
- The Rust toolchain already carries a full LLVM back end and a linker. A C or
  C++ front end would reuse that, which is why it is cheap to add. Cheap to add
  is not the same as needed.

## 7. Platform constraints

These are the blockers. Each one is verified, not assumed.

| Constraint | State | Evidence |
| --- | --- | --- |
| No memory allocator | absent | `grep global_allocator` finds nothing |
| No heap | absent | no allocator, so `alloc` cannot be used |
| No GDT or IDT | absent | `grep gdt/idt/lgdt/lidt` finds nothing |
| No interrupt handling | absent | interrupts are never enabled; the kernel ends in `cli; hlt` |
| No page-table code | absent | paging is set by Limine, not by NOVA |
| Memory map and Higher Half Direct Map (HHDM) | validated, not used for allocation | K1 validates and reports both; the allocator is K3 |
| No user mode | absent | no `iretq`, no ring 3, no syscall entry |
| No ELF loader | absent | no loader, no user ABI |
| No stack unwinding | forbidden | the linker discards `.eh_frame` |
| No libc | absent | `no_std`, no runtime |
| No TLS | absent | no thread-local storage |
| Single core, no SMP | absent | not started |

Consequences:

1. A language that needs `malloc`, files, threads or a clock cannot run in the
   kernel today. That removes every managed runtime and most interpreters.
2. A language added to the *kernel* must not need a runtime. Freestanding Rust,
   C, restricted C++, Zig and assembly meet this rule.
3. A language added to *user space* needs an ELF loader, address spaces,
   syscalls and a runtime port.
4. A sandboxed interpreter is the cheapest route to many languages. It still
   needs an allocator and a host interface.

## 8. Language-by-language evaluation

Legend: **Now** = possible without new kernel work; **Soon** = needs the
allocator and basic kernel work; **Later** = needs user space; **Far** = needs a
runtime port or a large ABI project.

| Language | Host build today | Freestanding object today | In kernel | As NOVA process | Stage |
| --- | --- | --- | --- | --- | --- |
| Rust | yes | yes | yes, already | needs user space | keep |
| C | needs a front end | yes, after clang | yes, after L-C link | needs user space | available option |
| C++ | needs a front end | yes, restricted subset | yes, carefully | needs user space | available option, restricted |
| Assembly | needs nasm or clang | yes | yes | not a process language | use where needed |
| Zig | not installed | yes, one download | yes | needs user space | optional |
| Swift | not installed | experimental | experimental | no | experimental only |
| Go | not installed | **no** | no | only through WASI | far |
| C# | yes (.NET 11) | **no** | no | needs a .NET port | far |
| Java | yes (JDK 17) | **no** | no | needs a JVM port | far |
| Kotlin | needs kotlinc | **no** | no | needs JVM or Kotlin/Native port | far |
| JavaScript | yes (Node 26) | **no** | no | needs an engine port | later |
| TypeScript | yes, through Node | **no** | no | compiles to JavaScript | later |
| Lua | not installed | **no** | possible, small | needs allocator and C shim | later |
| Python | yes (3.14) | **no** | no | needs MicroPython or CPython port | later |
| PowerShell | yes | no | no | never | host-only |
| WebAssembly | no toolchain yet | yes, via Rust | interpreter only | needs a runtime | later, high value |
| GLSL | no | no | no | no | blocked, no GPU backend |

### 8.1 Rust

- Current: kernel, crates, all tests. `no_std`, `no_main`, custom linker script,
  higher-half base `0xffffffff80000000`.
- Freestanding: proven by the existing build.
- Missing for more Rust: a global allocator, then `alloc` (`Vec`, `Box`,
  `String`). The sysroot already ships `liballoc` for the target.
- Do not add external crates until a vendor or lock policy exists. Zero crates
  today is a strength.

### 8.2 C

- Current: only third-party Limine source, protected, not built.
- Strength: the C ABI is the interchange point that every compiler and every
  portable driver library already speaks. Firmware tables, ACPI and many driver
  ports are C.
- Weakness: C removes memory safety. It is the wrong default for new kernel
  logic.
- Requirements if adopted: a C front end (clang or `zig cc`), flags
  `-ffreestanding -fno-stack-protector -mno-red-zone -mcmodel=kernel -fno-pic`,
  and a link step through `rust-lld`.
- Verdict: a capability worth having. Not a foundation for all drivers and not
  a default language.

### 8.3 C++

- Current: none.
- Viable only as a restricted subset. Exceptions, RTTI, thread-safe statics,
  global constructors and the standard library need runtime support that does
  not exist.
- Required flags: `-ffreestanding -fno-exceptions -fno-rtti
  -fno-threadsafe-statics -fno-use-cxa-atexit -fno-stack-protector
  -mno-red-zone`.
- Verdict: evaluate on its own merits. Use only where a component gains real
  value, for example a ported driver or a third-party library with a C++ API.
  Do not let C++ spread into core kernel interfaces.

### 8.4 Assembly

- Current: inline `asm!` only.
- External assembly needs a syntax choice: GNU (`clang -c file.S`) or Intel
  (`nasm`).
- Verdict: GNU syntax with the chosen C front end, because it needs no extra
  install. Add `nasm` only if a port needs Intel syntax. Assembly stays limited
  to entry code, CPU setup, interrupt stubs and context switches.

### 8.5 Zig

- Current: not installed.
- Facts: Zig targets `x86_64-freestanding` with no libc and no sysroot. The
  standard library works without an OS. One download gives a compiler and a
  cross linker.
- Two possible roles: a Zig component, or `zig cc` as the C/C++ compiler.
- Verdict: a credible alternative to clang, not an addition to it. Choose one
  C front end.

### 8.6 Go

- Current: not installed.
- Facts: the Go compiler supports Windows, Linux, macOS, the BSDs, Plan 9 and
  `wasip1`. There is no bare-metal `x86_64` port. The runtime needs an OS for
  threads, memory and timers.
- Verdict: far. Go could run only through WASI or a full runtime port.

### 8.7 Swift

- Current: not installed.
- Facts: Embedded Swift removes reflection and runtime metadata and produces
  freestanding objects. The official documentation calls it experimental, and
  public releases do not fully support it. x86-64 kernel work needs a custom
  toolchain.
- Verdict: experimental only. Never a project dependency without approval.

### 8.8 C\#

- Current: .NET SDK 11 on the host.
- Facts: Native AOT compiles to native code for Windows and Linux targets, needs
  the platform C toolchain, and needs a platform abstraction layer. There is no
  bare-metal target.
- Verdict: far, and host tools only for now.

### 8.9 Java and Kotlin

- Current: JDK 17 on the host. No Kotlin compiler.
- Facts: a JVM needs threads, files, a clock and a large runtime. Kotlin runs on
  the JVM or through Kotlin/Native, which expects a C library.
- Verdict: far. Not a realistic early target.

### 8.10 JavaScript and TypeScript

- Current: Node 26 on the host only.
- Facts: V8 cannot be ported in reasonable time. QuickJS is small, MIT-licensed
  C and portable, but needs memory and a host interface. TypeScript is not a
  runtime; it compiles to JavaScript.
- Verdict: later, and only through a small engine chosen deliberately.

### 8.11 Lua

- Current: not installed.
- Facts: Lua 5.4 is small, MIT-licensed C, and needs only a custom allocator and
  a few replaceable C library functions.
- Value: a scripting surface for configuration, tooling and plug-ins with a
  small, auditable attack surface.
- Verdict: a strong first scripting candidate, after the allocator exists.

### 8.12 Python

- Current: 3.14 on the host only.
- Facts: CPython needs POSIX. MicroPython is MIT, written in C, and designed for
  constrained systems.
- Verdict: later. Useful for user automation, not before user space.

### 8.13 PowerShell

- Current: all nine build and test scripts.
- Verdict: host-only. It is not a NOVA language and never will be. Keep it as
  the canonical host automation language, because it already works here.

### 8.14 WebAssembly and WASI

- Current: nothing. Rust can emit `wasm32-unknown-unknown` and `wasm32-wasip1`
  if those targets are added.
- Why it matters: one sandboxed format can carry Rust, C, C++, Zig and Go
  programs. It gives memory isolation without a full process model, and fuel
  metering gives a CPU budget.
- Facts: `wasmi` is a Rust interpreter that runs without `std` when default
  features are off, is dual MIT/Apache-2.0, and supports fuel metering. `wasm3`
  is a C interpreter with a very small footprint. Wasmtime needs an OS.
- Requirements in NOVA: a linear-memory allocator, a host function table, and a
  defined import and export ABI.
- Verdict: later, but the highest-value language project after the allocator.
  It multiplies the value of every other language.

### 8.15 GLSL

- Current: none.
- Verdict: blocked. No GPU driver, no shader compiler, no backend. Installing a
  shader compiler on Windows would not change that.

## 9. Language strategy: no single foundation

The previous revision of this plan put C first and called it "the base of every
driver port". That was too strong. This section replaces it.

### 9.1 Selection criteria

Each component is judged on these, in this order:

1. **Safety.** Memory safety matters most in kernel and service code.
2. **Fit for the job.** Driver port, parser, UI, script, or build tool.
3. **Interoperability.** Can it speak the chosen ABI without a runtime?
4. **Tooling.** Compiler quality, debugger, formatter, test runner.
5. **Memory and performance.** Bounded memory, predictable timing.
6. **Licence and redistribution.** Can the result be shipped under the project
   licence?
7. **Maintenance.** Who fixes bugs, and how often does the language change?
8. **Cost to keep working.** Every language is a permanent build and CI cost.

### 9.2 Role-based recommendations

These are recommendations, not decisions.

| Role | First choice | Alternative | Why |
| --- | --- | --- | --- |
| Kernel core, memory, scheduling, IPC | Rust | — | memory safety without a GC, already proven here |
| CPU entry, interrupt stubs, context switch | Assembly, inside Rust | C | small, hand-checked, no runtime |
| Hardware drivers written new | Rust | Zig | safe MMIO and bounds checks |
| Ported drivers and firmware tables (ACPI, PCI quirks) | C | C++, Zig | the reference code and ABI are C |
| Third-party libraries | whichever the library uses, behind a thin boundary | — | rewriting a library is usually waste |
| System services | Rust | C++ | long-running, security-sensitive |
| Native applications | Rust | C++, C#, Zig | needs a stable toolkit, not yet designed |
| Application scripting | Lua or WebAssembly | MicroPython | small sandbox, low memory |
| Build and host tools | PowerShell | Python, C# | already installed and proven |
| SDK and developer tools | undecided | C#, Rust | depends on the application toolkit |

Notes:

- Rust stays an important systems-language option. Nothing here replaces it.
- C and C++ are evaluated separately. Sharing a compiler does not make them the
  same choice. C++ carries more runtime assumptions and more complexity.
- Zig is a genuine option for new systems code and as the C compiler. It is not
  required.
- C# for applications is plausible only after a runtime and UI toolkit exist.
  It is listed for completeness, not as a near-term step.

### 9.3 Recommended adoption order

Ordered by dependency and cost, not by preference.

| Order | Item | Level | Status | Reason |
| --- | --- | --- | --- | --- |
| 1 | Keep Rust for the kernel | L-C | current | it works and it is the safest option today |
| 2 | Allocator, then `alloc` in Rust | L-C | foundational | needed by parsers, drivers and every runtime |
| 3 | Choose one C front end (clang or Zig) | L-B | capability | opens C, C++, assembly and ported libraries |
| 4 | One small C or C++ link test | L-C | validation | proves the ABI before any port is planned |
| 5 | WebAssembly sandbox | L-C | later but high value | one runtime serves many languages |
| 6 | Lua | L-C | later | small scripting surface |
| 7 | User-space process, ELF loader, syscalls | L-D | foundational for apps | the gate to application languages |
| 8 | MicroPython, QuickJS | L-D | later | scripting with a process boundary |
| 9 | Go, Swift, C#, Java, Kotlin | far | ambition | months of runtime work each |

The order does not make C the foundation. It says: keep Rust, get memory, then
add a C compiler as a *capability*, then prove it once. Which driver uses which
language stays a per-component decision.

### 9.4 What is deliberately not first

- C# and Java: large runtime ports, and no application toolkit exists.
- Go: no bare-metal target.
- Python: CPython needs POSIX.
- JavaScript: one engine port is a project on its own.
- Any language whose only value is popularity.

## 10. Configuration and data formats in the repository

Formats are not languages. They are listed because the assignment asks for
them. The wider file-format plan, including documents, spreadsheets,
presentations, databases and media, is in
[`../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md`](../applications/FILE-FORMAT-COMPATIBILITY-PLAN.md).

| Format | In use | Verdict |
| --- | --- | --- |
| TOML | 20 files: Cargo, toolchain, cargo config, rustfmt | keep. Best candidate for future system configuration: simple, typed, no surprises |
| JSON | 3 `.vscode` files | keep for machine interchange. Small parser, no comments |
| YAML | 1 CI workflow | host-only. Do not adopt inside NOVA: anchors and implicit typing are hard to validate |
| XML | none | do not adopt as a configuration language. It is required for office formats, which is a different job |
| INI / CFG | none; Limine has its own `key: value` syntax | define a strict grammar before adopting anything |
| CMake, Make, MSBuild | Limine release file only | do not adopt. Cargo is the build system |
| Cargo | the build system | keep |
| Linker script | `kernel/linker.ld` | keep; version it with the ABI |

Two rules for the future:

1. One format per job. TOML for human-authored configuration, JSON for
   machine-generated data.
2. Any format parsed by the kernel needs a hand-written parser with size limits
   and tests. No third-party parser in ring 0.

## 11. ABI and FFI strategy

This is what makes multi-language support real instead of decorative.

1. **One interchange ABI: the System V x86-64 C ABI.** Every language must
   expose and consume `extern "C"` functions with `#[repr(C)]` types. This is a
   technical fact about compilers, not a preference for the C language.
2. **No exceptions across boundaries.** C++ is compiled with exceptions off.
   Rust panics abort.
3. **No unwinding.** The linker discards `.eh_frame`. This stays.
4. **No global constructors.** C++ objects are initialised by explicit calls in
   a defined order.
5. **No shared libraries.** Static linking only until an ELF loader and a
   relocation model exist.
6. **No TLS.** A language that needs thread-local storage waits for the
   scheduler.
7. **Explicit allocator passing.** Any language that allocates receives an
   allocator interface. It never calls a hidden global `malloc`.
8. **One error path.** Every language maps failure to a NOVA error value. No
   aborts inside drivers.
9. **Symbol discipline.** Prefix exported symbols (`nova_c_*`) and check them
   with `llvm-nm` in a test.
10. **Target flags are the contract.** `-mno-red-zone`, `-mcmodel=kernel`,
    `-fno-pic`, no stack protector. A component that cannot accept these flags
    is not eligible for kernel linkage.

## 12. Staged language plan

The six groups the assignment asks for.

### Group 1: Supported today

- Rust: kernel and crates, freestanding, tested.
- PowerShell: build, test and verification scripts.
- Inline assembly through Rust `asm!`.

### Group 2: Can join the build now, host side only

- Python: optional extra automation. It adds a second host scripting language
  with no kernel benefit. Recommendation: allow it for one-off analysis, do not
  make it a build dependency.
- CMake, Make, MSBuild: not required. Do not add.
- Node.js, .NET, JDK: installed, unrelated to NOVA binaries. Leave them alone.

No host-only addition is worth the maintenance cost today. The build works.

### Group 3: Compile for NOVA with limited extra infrastructure

1. C with one chosen front end.
2. C++ with the same front end and a restricted subset.
3. Assembly in GNU syntax through that front end.
4. Zig as an alternative compiler, if chosen instead of clang.

Estimated work: one new build path, a flag set kept in one place, and a link
check. Keep it outside Cargo first, so Cargo remains the single source of truth
for Rust.

### Group 4: Need a user-space runtime

- Lua, WebAssembly, MicroPython, QuickJS, TypeScript through a JavaScript engine.
- All need: memory management, a heap, syscalls or a host shim, and a process or
  sandbox boundary.

### Group 5: Need substantial kernel or ABI work

- Go, C#, Java, Kotlin, full Swift, and dynamic linking for any of them.

### Group 6: Optional or experimental

- Zig as a second systems language, Embedded Swift, Kotlin/Native, GLSL, and any
  proprietary SDK.

## 13. Required dependencies and infrastructure

| Stage | Dependency | Cost | Licence | Notes |
| --- | --- | --- | --- | --- |
| C / C++ / assembly | clang + lld, or `zig cc` | one install, one script path | Apache-2.0 with LLVM exception; Zig MIT | build tool only, not shipped |
| Optional assembler | nasm | one install | BSD-2-Clause | only if a port needs Intel syntax |
| Rust structures | global allocator in the kernel | code and tests | NOVA GPL-3.0-or-later | needs memory management first |
| WebAssembly | `wasmi` crate or `wasm3` source | one vendored dependency | MIT/Apache-2.0; MIT | pin, vendor, checksum |
| Lua | Lua 5.4 source | vendor drop | MIT | custom allocator required |
| MicroPython, QuickJS | source | large vendor drop | MIT | later |
| Go | toolchain | large | BSD-3-Clause | no bare-metal target |
| C# | .NET runtime port | very large | MIT + Microsoft terms | not for NOVA binaries yet |
| Java | JVM port | very large | GPL-2.0 with Classpath Exception | licence review required |

Every drop goes into `third-party/` with a version, checksum, licence text and
duties recorded in [`third-party/INVENTORY.md`](../../third-party/INVENTORY.md).

## 14. Estimated engineering complexity

Planning ranges, not commitments, for one experienced developer.

| Work item | Range | Main risk |
| --- | --- | --- |
| C front end install and freestanding flags | 0.5 day | flags that produce code which faults |
| One C function linked into the kernel | 1 to 3 days | ABI mismatch, stack alignment |
| C++ freestanding subset | 3 to 5 days | hidden runtime calls (`__cxa_*`) |
| External assembly routine | 1 to 2 days | syntax and section placement |
| Allocator and `alloc` in the kernel | 5 to 10 days | needs the memory map and a heap design |
| `no_std` TOML parser | 3 to 5 days | correctness and size limits |
| WebAssembly interpreter | 15 to 30 days | host ABI, memory limits, fuel, tests |
| Lua port | 10 to 20 days | C library shims |
| ELF loader, syscalls, ring 3 | 30 to 60 days | security-critical; needs paging and scheduling |
| MicroPython or QuickJS | 1 to 3 months each | POSIX assumptions |
| Go runtime | 6 to 12 months | threads, signals, memory model |
| .NET or JVM | 12+ months | platform layer, JIT, security model |

## 15. Security concerns

1. C and C++ remove memory safety. A driver bug becomes a kernel bug.
2. NOVA owns no mitigations yet: no stack protector policy, no NX it controls,
   no W^X, no ASLR, no guard pages.
3. A JIT needs W^X page permissions that do not exist. Prefer interpreters.
4. An interpreter is a new attack surface. Linear-memory bounds, recursion
   limits and fuel limits are mandatory.
5. Zero external crates today is a strength. Each new one needs review, a pin,
   a checksum and a licence entry.
6. A host compiler says nothing about NOVA. Every claim needs a QEMU boot test.
7. Debugging is serial output only. Multi-language kernels make debugging
   harder. Improve diagnostics first.
8. Code generation changes with LLVM versions. Record the compiler version with
   the kernel hash.

## 16. Licensing concerns

The project is GPL-3.0-or-later. That decides what can be linked.

| Component | Licence | Position |
| --- | --- | --- |
| Rust toolchain, core, std | MIT/Apache-2.0 | fine; not shipped |
| clang, LLVM, lld | Apache-2.0 with LLVM exception | fine; build tool |
| Zig | MIT | fine |
| wasmi | MIT/Apache-2.0 | fine; record the choice |
| wasm3, Lua, MicroPython, QuickJS | MIT | fine |
| Go runtime | BSD-3-Clause | fine, but the port is research |
| .NET runtime | MIT plus Microsoft redistribution terms | review before any binary ships |
| OpenJDK | GPL-2.0 with Classpath Exception | **legal review required** before linking |
| MSVC runtime libraries | Microsoft terms | Windows only; must not enter NOVA images |
| EDK II / OVMF | BSD-2-Clause-Patent | already an open item |

Rules:

- Do not change the root licence or legal text. That is an owner decision.
- A dependency with no licence file is not adopted.
- Attribution alone does not satisfy every licence. Add notices when code is
  distributed inside an image.

## 17. Roadmap L0 to L7, corrected

The earlier revision mixed immediate work with long-term ambition. This table
separates them. It is separate from the M0 to M16 system milestones in
[`ROADMAP.md`](../../ROADMAP.md).

| ID | Milestone | Depends on | Classification | Note |
| --- | --- | --- | --- | --- |
| L0 | Repeatable toolchain inventory | none | **foundational, done** | `scripts/Report-Toolchains.ps1` runs and reads only |
| L1 | One C function linked into the kernel | M0, a C front end | **next, small, needs approval** | proves the ABI once; not a driver strategy |
| L2 | C++ subset in the kernel | L1 | premature | no component needs it yet |
| L3 | External assembly routine | L1 | premature | inline assembly covers today's needs |
| L4 | Allocator and `alloc` | M1, M3 | **foundational** | the real unlock; cannot start before memory management |
| L5 | WebAssembly sandbox | L4, M2, M4 | long-term | highest-value runtime project, but needs memory and interrupts |
| L6 | Lua surface | L4, L5, M7 | long-term | needs a file system and configuration source |
| L7 | User-space runtime host | M4, M8, M14 | long-term | the gate to application languages |

Corrections against the first version:

- L2 and L3 were not foundational. They are optional proofs of concept and are
  marked premature. Do them only when a real component needs them.
- L1 is not the beginning of a C kernel. It is one link test. It needs approval
  and it is not approved in this document.
- L5 and L6 were moved later because they need memory management and, for Lua,
  a file system. Without those they cannot be tested.
- L7 was moved behind the application framework (M14), because a runtime host
  with no application model has nothing to run.
- No dates or completion times are promised anywhere in this table.

Dependencies in plain terms: nothing beyond L0 can start until M0 (a trusted
verification chain) is finished. L4 needs real memory management. L5 to L7 need
processes and user space.

## 18. Immediate priorities and long-term ambitions

**Immediate engineering priority** is not language work. It is:

1. M0: a trusted verification chain, including the one unexplained test failure.
2. M1 and M3: the kernel owns its machine state and its memory.
3. M4: interrupts, timer and a first thread.

Language work supports those. The only language item that fits beside them is
L0, which is done, and possibly the single L1 link test.

**Long-term ambition:**

- a sandboxed WebAssembly runtime as the portable application format;
- a small scripting surface for configuration and plug-ins;
- a native application toolkit that several languages can target;
- optional managed runtimes (C#, Java, Go) only if a real need appears.

**Deferred, not dropped:** C++, Zig components, Swift, Kotlin, Go, Java, C#.

## 19. First practical milestone, as a recommendation

This is a proposal. It is not approved. Do not start it before B-1 and B-2 in
section 20 are answered.

**L1: one C function called from the Rust kernel, proven by the boot test.**

Scope:

1. Choose one C front end: clang, or `zig cc`. Record the choice and version.
2. Add one file, for example `kernel/c/serial_probe.c`, exporting
   `void nova_c_probe(void)` that writes a fixed string to COM1.
3. Compile it with `--target=x86_64-unknown-none -ffreestanding
   -fno-stack-protector -fno-pic -mno-red-zone -mcmodel=kernel -O2 -c`, with
   the flags held in one place.
4. Declare `extern "C" { fn nova_c_probe(); }` in the kernel and call it after
   the existing banner.
5. Add the serial marker to `scripts/Test-NOVA.ps1`.

Acceptance criteria:

- `cargo fmt --all -- --check` passes.
- `cargo test --workspace --exclude nova-kernel` passes.
- `scripts/Build-NOVA.ps1` produces a new ISO and checksum.
- `scripts/Test-NOVA.ps1` passes and the serial log shows the C marker.
- `llvm-nm` shows exactly one new exported symbol.
- `tools/limine/limine.c` keeps its checksum.
- No allocator, libc, crate or licence change.

Why it is reasonable: it proves the ABI in the real kernel, it is small and
reversible, and it creates the build pattern that C++, assembly and Zig would
reuse. Why it is not urgent: the kernel has no driver to write yet, and the
memory work matters more.

## 20. Decisions

Nothing in this document approves a language. The tables separate the four kinds
of decision.

### 20.1 Existing project decisions

| ID | Decision | State |
| --- | --- | --- |
| A-1 | No mandated primary language, no quotas; Rust primary by current practice | resolved 2026-12-10 |
| D-010 | Language policy wording | resolved |
| — | Licences are not changed without approval | standing rule |
| — | `tools/` and the Limine C source are protected | standing rule |

### 20.2 Recommendations awaiting approval

| ID | Recommendation | Effect if approved | Effect if not approved |
| --- | --- | --- | --- |
| B-1 | Choose clang as the single C/C++ front end | one install, one build path | stay Rust-only; C ports wait |
| B-2 | Allow one C link test in the kernel (L1) | one file, one call, boot test | no C linkage at all |
| B-3 | Write the C++ subset rules before any C++ code | a short standards addition | C++ stays unavailable |
| B-5 | Choose `wasmi` if a WebAssembly runtime is built | a named dependency | choice stays open |
| B-6 | Do not ship a scripting surface in the first release | scope stays small | scripting becomes a release task |
| B-7 | Per-file SPDX headers | a repository-wide edit | headers stay in central files |

These are not approved by this document. B-1 and B-2 are the only ones that
matter in the near term.

### 20.3 Decisions that must wait for later architecture

| ID | Question | Blocked by |
| --- | --- | --- |
| B-4 | Allocator design and heap placement | M1, M3 |
| B-10 | Application toolkit and UI binding for native apps | M14, the desktop design |
| B-11 | Sandbox model for interpreters: process, capability, or library | M4, M12 |
| B-12 | Whether a managed runtime is ever a release goal | user need, not technology |
| B-13 | Native executable format and ABI stability | A-7 |

### 20.4 Dependencies needing technical or legal investigation

| ID | Subject | Why |
| --- | --- | --- |
| I-1 | OpenJDK (GPL-2.0 with Classpath Exception) linked into a GPL-3.0 project | licence compatibility question |
| I-2 | .NET runtime redistribution terms | shipping a runtime and libraries |
| I-3 | Codec patents for audio and video | independent of the software licence |
| I-4 | Firmware redistribution for GPU drivers | separate from source licences |
| I-5 | Vendor policy for crates and vendor drops | reproducibility and supply chain |

No legal conclusion is drawn here. Each needs a qualified review before use.

## 21. Limits of this assessment

- The owner's catalogue document was not available. Section 8 covers the
  languages named in the assignment, not the catalogue's exact wording.
- No C, C++, Zig or Swift build was attempted. Those compilers are not
  installed, so their freestanding behaviour is documented from official
  documentation, not measured here.
- No language was run on NOVA. Nothing here is a support claim.
- Estimates are planning ranges.
- File formats are planned separately and are not covered in depth here.

## 22. Change log

| Date | Change |
| --- | --- |
| 2026-12-10 | Created. Inventory, four support levels, per-language findings, staged plan, L0 to L7, L1 proposal. |
| 2026-12-10 | Revised after owner review. C is no longer described as the foundation of drivers. Language choice is role-based. Roadmap L0 to L7 reclassified as foundational, next, premature or long-term. Decisions split into four groups. File-format planning moved to its own document. |
