# NOVA OS Language and Toolchain Support Plan

**Status:** Proposal for owner approval. No code, runtime or dependency is added
by this document.
**Written:** 2026-12-10.
**Measured against:** `main` at `7623702`, and the development machine described
in section 4.
**Related:** [`ROADMAP.md`](../../ROADMAP.md),
[`../audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md`](../audit/LANGUAGE-AND-LICENSING-REPORT-2026-12-10.md),
[`REPOSITORY-AND-ENGINEERING-STANDARDS.md`](REPOSITORY-AND-ENGINEERING-STANDARDS.md),
[`NOVA-OS-PROJECT-DECISIONS.md`](NOVA-OS-PROJECT-DECISIONS.md).

> The owner's catalogue file
> `NOVA-OS-Programming-Languages-and-Configuration-Formats-Catalog.md` was not
> present in the workspace when this plan was written. The plan covers every
> language and format named in the assignment. Send the catalogue and the
> table in section 8 can be checked against it line by line.

## 1. Purpose

NOVA OS has one working language: Rust, in a freestanding kernel. It has one
working host language: PowerShell. It has no user space at all.

The owner wants broader language support without adding complexity before the
system can carry it. This document answers one question:

> Which language can be added at which stage, and what must exist first?

It does not promise a language because its compiler runs on Windows. A compiler
on the development machine proves nothing about the operating system.

## 2. How to read the support levels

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

## 3. Method and evidence

Every status below comes from a command that was run, not from a folder name.

| Check | Command | Result |
| --- | --- | --- |
| Language inventory | `git ls-files` by extension, `wc -c` | section 4 |
| Rust toolchain | `rustc -V`, `cargo -V`, `rustup toolchain list`, `rustup target list --installed`, `rustup component list --installed` | section 5 |
| Host compilers | `command -v` for cl, gcc, clang, nasm, ld, go, lua, zig, swift, dotnet, java, python, node | section 5 |
| MSVC toolset | direct search under `Microsoft Visual Studio/18/Community/VC` | section 5 |
| Kernel constraints | `grep` for `global_allocator`, `alloc::`, `syscall`, `cr3`, `pgtable`, `gdt`, `idt` | zero matches |
| External crates | `grep -c 'source = "registry' Cargo.lock` | 0 |
| Kernel link | `.cargo/config.toml`, `kernel/linker.ld` | higher half, custom script |
| Formats in use | `git ls-files` for toml, json, yml, conf, ld, Makefile | section 9 |

Commands were run on 2026-12-10 on the owner's Windows machine. Results are
recorded in section 5 and in the final report.

## 4. Current language inventory

Measured at `aa9147c`. Only documentation changed since then.

| Language | Files | Bytes | Where | Level |
| --- | --- | --- | --- | --- |
| Rust | 19 | 91,197 | `kernel/`, `crates/*/src/` | L-C |
| C | 1 | 69,094 | `tools/limine/limine.c`, protected | L-A (third-party, not NOVA code) |
| C header | 1 | 164,984 | `tools/limine/limine-bios-hdd.h` | not compiled by NOVA |
| PowerShell | 9 | 47,244 | `scripts/*.ps1` | L-A |
| Markdown | 34 | 238,301 | repository documentation | not code |
| TOML | 20 | - | Cargo, toolchain, cargo config | data |
| JSON | 3 | - | `.vscode/*.json` | data |
| YAML | 1 | - | `.github/workflows/rust-check.yml` | data |
| Limine config | 1 | - | `boot/limine/limine.conf` | data |
| Linker script | 1 | - | `kernel/linker.ld` | build input |
| Makefile | 1 | - | `tools/limine/Makefile`, third-party release file | not used by NOVA |
| Assembly | 0 files | - | inline `asm!` in `kernel/src/main.rs` | L-C (inline only) |

Facts that follow from the table:

- NOVA-authored code is Rust and PowerShell only.
- All C in the repository is the Limine bootloader release. NOVA does not
  compile it, and it is protected.
- No C++, no C#, no Java, no Go, no JavaScript, no Lua, no Python is tracked.
- There is no `.S`, `.asm` or `.s` file. Boot entry is Limine's `_start` into
  the Rust `_start` symbol.
- The workspace has zero external Rust crates. `Cargo.lock` lists no registry
  source.

## 5. Current toolchain inventory

Measured on the development machine.

| Tool | State | Version | Notes |
| --- | --- | --- | --- |
| `rustc` | ready | 1.100.1 | toolchain `stable-x86_64-pc-windows-msvc` |
| `cargo` | ready | 1.100.1 | workspace build and test driver |
| `rustup` | ready | 1.29.3 | manages targets and components |
| Rust target `x86_64-unknown-none` | ready | std component installed | `core`, `alloc`, `compiler_builtins` in sysroot |
| Rust components | ready | rustfmt, clippy, rust-src, llvm-tools, rust-docs | Clippy is installed but not run in CI |
| `rust-lld` | ready | with toolchain | bare-metal targets link with it |
| LLVM utilities | ready | with `llvm-tools` | `llvm-ar`, `llvm-objcopy`, `llvm-nm`, `llvm-objdump`, `llvm-size`, `llc` |
| `clang` | **missing** | - | no C/C++ front end on PATH |
| `gcc` | **missing** | - | none |
| `nasm` | **missing** | - | no external assembler |
| MSVC `cl.exe` | installed, not on PATH | 14.52.37025 | VS 18 Community; needs a Developer PowerShell |
| MSVC `link.exe` | installed, not on PATH | 14.52.37025 | same |
| MSBuild | installed, not on PATH | VS 18 | same |
| Windows SDK | ready | 10.0.26100.0 | several older SDKs also present |
| Python | ready | 3.14.10 | also 3.15 and a uv-managed 3.14 |
| Node.js / npm | ready | 26.12.1 / 11.20.0 | no JavaScript in the repository |
| .NET SDK | ready | 10.0.404 and 11.0.100 | no .NET code in the repository |
| JDK | ready | 17.0.21 (Adoptium) | no Java code in the repository |
| CMake | ready | 4.5.1 | not used by NOVA |
| Git | ready | 2.56.0 | |
| xorriso | ready | MSYS2 | found by the build script fallback path |
| QEMU x86_64 | ready | Program Files | found by the test script fallback path |
| Go, Lua, Zig, Swift, Kotlin, Ruby, PHP, Deno, make, ninja | **missing** | - | not installed |

Important reading of this table:

- The presence of .NET, the JDK, Node and Python means the owner can *write*
  tools. It does not mean NOVA can run anything they produce.
- There is no C compiler available to the build today. MSVC exists on the
  machine, but it is a Windows compiler. It cannot produce freestanding kernel
  objects, and its runtime libraries must not be linked into NOVA.
- The Rust toolchain already contains a full LLVM back end and linker. Adding a
  C/C++ front end is a smaller step than it looks.

## 6. Platform constraints that decide language adoption

These are the blockers. Each one is verified, not assumed.

| Constraint | State | Evidence |
| --- | --- | --- |
| No memory allocator | absent | `grep global_allocator` finds nothing |
| No heap | absent | no allocator, so `alloc` cannot be used |
| No GDT or IDT | absent | `grep gdt/idt/lgdt/lidt` finds nothing |
| No interrupt handling | absent | interrupts are never enabled; kernel halts with `cli; hlt` |
| No page-table code | absent | paging is set up by Limine, not by NOVA |
| No memory map use | absent | only the framebuffer request is used |
| No user mode | absent | no `iretq`, no ring 3, no syscall entry |
| No ELF loader | absent | no loader code, no user ABI |
| No stack unwinding | forbidden | kernel discards `.eh_frame` |
| No libc | absent | `no_std`, no runtime |
| No TLS | absent | no thread-local storage, needed by many runtimes |
| Single core, no SMP | absent | not started |

Consequences for language support:

1. Any language that needs `malloc`, `printf`, files, threads or a clock cannot
   run in the kernel today. That removes every managed runtime and every
   script engine that expects a C library.
2. Adding a language to the *kernel* must not need a runtime. Freestanding C,
   C++ with restrictions, Zig, and Rust `core` meet this rule.
3. Adding a language to *user space* is a different project. It needs an ELF
   loader, address spaces, syscalls, and a runtime port.
4. A sandboxed interpreter is the cheapest route to many languages, because one
   runtime can serve them all. It still needs an allocator and a host interface.

## 7. What each language can reach, and when

Legend: **Now** = possible without new kernel work; **Soon** = needs the
allocator and basic kernel work; **Later** = needs user space; **Far** = needs a
runtime port or a large ABI project.

| Language | Host build today | Freestanding object today | In kernel | As NOVA process | Verdict |
| --- | --- | --- | --- | --- | --- |
| Rust | yes | yes | yes, already | needs user space | keep as kernel language |
| C | needs a front end | yes, after clang | yes, after L-C link | needs user space | add second |
| C++ | needs a front end | yes, restricted subset | yes, carefully | needs user space | add third |
| Assembly | needs nasm or clang | yes | yes | not a process language | add with C |
| Zig | not installed | yes, one download | yes | needs user space | optional compiler alternative |
| Go | not installed | **no** | no | only through WASI | far |
| Swift | not installed | experimental | experimental | no | experimental only |
| C# | yes (.NET 11) | **no** | no | needs a .NET port | far |
| Java | yes (JDK 17) | **no** | no | needs a JVM port | far |
| Kotlin | needs kotlinc | **no** | no | needs JVM or Kotlin/Native port | far |
| JavaScript | yes (Node 26) | **no** | no | needs an engine port | later, via an engine |
| TypeScript | yes, through Node | **no** | no | compiles to JavaScript | later, with JavaScript |
| Lua | not installed | **no** | possible, small | needs allocator and C shim | soon-ish |
| Python | yes (3.14) | **no** | no | needs MicroPython or CPython port | later |
| PowerShell | yes | no | no | never | host-only, keep |
| WebAssembly | no toolchain yet | yes, via Rust | interpreter only | needs a runtime | later, high value |
| GLSL | no | no | no | no | wait for a GPU backend |

### 7.1 Rust

- Current: kernel, crates, all tests. `no_std`, `no_main`, custom linker script,
  higher-half base `0xffffffff80000000`.
- Freestanding: proven by the existing build.
- Missing for more Rust: a global allocator, then `alloc` (`Vec`, `Box`,
  `String`). The sysroot already ships `liballoc` for the target.
- Do not add external crates until a vendor or lock policy exists. The workspace
  currently has zero, which is a strength.

### 7.2 C

- Current: only third-party Limine source, protected, not built.
- Why add it: the C ABI is the interchange format for drivers, firmware tables,
  ACPI, and portable libraries. Ported drivers will be C.
- Requirements: a C front end (clang, or `zig cc`), flags
  `-ffreestanding -fno-stack-protector -mno-red-zone -mcmodel=kernel
  -fno-pic`, and a link step through `rust-lld`.
- Risk: C in the kernel gives up Rust's memory safety. Keep the boundary small
  and typed.

### 7.3 C++

- Current: none.
- Status: viable with a restricted subset. Exceptions, RTTI, thread-safe
  statics, global constructors and the standard library all need runtime
  support that does not exist.
- Required flags: `-ffreestanding -fno-exceptions -fno-rtti
  -fno-threadsafe-statics -fno-use-cxa-atexit -fno-stack-protector
  -mno-red-zone`.
- Verdict: use only where a component gains real value. Do not let C++ spread
  into core kernel interfaces.

### 7.4 Assembly

- Current: inline `asm!` only.
- External assembly needs a syntax choice: GNU (`clang -c file.S`) or Intel
  (`nasm`). Both cost one dependency.
- Verdict: add GNU syntax with clang, because it reuses the C front end. Add
  `nasm` only if a ported driver needs it.

### 7.5 Zig

- Current: not installed.
- Facts: Zig targets `x86_64-freestanding` with no libc and no sysroot. The
  standard library works without an OS. One download gives a compiler and a
  cross linker.
- Two possible roles: a Zig component, or `zig cc` as the C/C++ compiler with no
  separate install.
- Verdict: optional. Choose one C front end. Do not install both clang and Zig
  without a reason.

### 7.6 Go

- Current: not installed.
- Facts: the Go compiler supports Windows, Linux, macOS, the BSDs, Plan 9 and
  `wasip1`. There is no bare-metal `x86_64` port. The Go runtime needs an OS for
  threads, memory and timers.
- Verdict: far. A Go program could run only through WASI or a full Go runtime
  port. Neither is near.

### 7.7 Swift

- Current: not installed.
- Facts: Embedded Swift removes reflection and runtime metadata and produces
  freestanding objects. Public releases do not fully support it; the official
  documentation calls it experimental. Toolchain work for x86-64 kernels exists
  but needs a custom toolchain.
- Verdict: experimental only. Do not make it a project dependency.

### 7.8 C#

- Current: .NET SDK 11 on the host.
- Facts: Native AOT compiles to native code for Windows and Linux targets. It
  needs the platform C toolchain and a platform abstraction layer. There is no
  bare-metal target.
- Verdict: far. C# is usable for *host* tools only.

### 7.9 Java and Kotlin

- Current: JDK 17 on the host. No Kotlin compiler.
- Facts: a JVM needs threads, files, a clock and a large runtime. Kotlin runs on
  the JVM or compiles through Kotlin/Native, which also expects a C library.
- Verdict: far. Not a realistic early target.

### 7.10 JavaScript and TypeScript

- Current: Node 26 on the host only.
- Facts: V8 cannot be ported in reasonable time. QuickJS is small, MIT-licensed
  C, and portable, but still needs memory and a host interface.
- TypeScript is not a runtime. It compiles to JavaScript and inherits whatever
  engine exists.
- Verdict: later, and only through a small engine that is chosen deliberately.

### 7.11 Lua

- Current: not installed.
- Facts: Lua 5.4 is small, MIT-licensed C, and has no OS dependency beyond a
  custom allocator and a few C library functions that can be replaced.
- Value: a scripting surface for configuration, tooling and plug-ins with a
  small and auditable attack surface.
- Verdict: the best first scripting language, after the allocator exists.

### 7.12 Python

- Current: 3.14 on the host only.
- Facts: CPython needs POSIX. MicroPython is MIT-licensed, written in C, and
  designed for constrained systems.
- Verdict: later. Useful for user-facing automation, not before user space.

### 7.13 PowerShell

- Current: all nine build and test scripts.
- Verdict: host-only. It is not a NOVA language and never will be. Keep it as
  the canonical host automation language, because it is already proven here.

### 7.14 WebAssembly and WASI

- Current: nothing. Rust can emit `wasm32-unknown-unknown` and
  `wasm32-wasip1` if the target is added.
- Why it matters: one sandboxed format can carry Rust, C, C++, Zig and Go
  programs. It gives memory isolation without a full process model, and fuel
  metering gives a CPU budget.
- Facts: `wasmi` is a Rust interpreter that runs without `std` when default
  features are off, is dual MIT/Apache-2.0, and supports fuel metering. `wasm3`
  is a C interpreter with a very small footprint. Wasmtime needs an OS.
- Requirements in NOVA: a linear-memory allocator, a host function table, and a
  defined ABI for imports and exports.
- Verdict: later, but the highest-value language project after C and C++. It
  multiplies the value of every other language.

### 7.15 GLSL

- Current: none.
- Verdict: blocked. No GPU driver, no shader compiler, no backend. Do not
  pretend shader support by installing a compiler on Windows.

## 8. Configuration and data format evaluation

Formats are not languages. They are listed because the assignment asks for
them.

| Format | In use | Verdict |
| --- | --- | --- |
| TOML | 20 files: Cargo, toolchain, cargo config, rustfmt | keep. Best candidate for future system configuration: simple, typed, no surprises |
| JSON | 3 `.vscode` files | keep for machine interchange. Small parser, no comments |
| YAML | 1 CI workflow | host-only. Do not adopt inside NOVA: anchors and implicit typing make it hard to validate |
| XML | none | do not adopt |
| INI / CFG | none; Limine has its own `key: value` syntax | define a strict grammar before adopting anything |
| CMake | none | do not adopt. Cargo is the build system |
| Make | only Limine's release file | third-party. Do not base the NOVA build on it |
| MSBuild | none | do not adopt |
| Cargo | the build system | keep |
| Linker script | `kernel/linker.ld` | keep; version it with the ABI |
| SPDX | `LICENSES.md`, licence files | keep; consider per-file headers as a separate approval |

Two rules for the future:

1. One format per job. TOML for human-authored configuration, JSON for
   machine-generated data. Nothing else inside NOVA.
2. Any format parsed by the kernel needs a hand-written parser with a size limit
   and a test suite. No third-party parser in ring 0.

## 9. ABI and FFI strategy

This is the part that makes multi-language support real instead of decorative.

1. **One interchange ABI: the System V x86-64 C ABI.** Every language must
   expose and consume `extern "C"` functions with `#[repr(C)]` types. Rust
   already supports this.
2. **No exceptions across boundaries.** C++ is compiled with exceptions off.
   Rust panics abort.
3. **No unwinding.** `.eh_frame` is discarded by the linker script. This stays.
4. **No global constructors.** C++ objects are initialised explicitly, by call,
   in a defined order.
5. **No shared libraries.** Static linking only until an ELF loader and a
   relocation model exist.
6. **No TLS.** A language that needs thread-local storage waits for the
   scheduler.
7. **Explicit allocator passing.** Any language that allocates receives an
   allocator interface. It never calls a hidden global `malloc`.
8. **One panic and error path.** Every language maps failure to a NOVA error
   value. No aborts inside drivers.
9. **Symbol discipline.** Prefix exported symbols (`nova_c_*`) and check them
   with `llvm-nm` in the test.
10. **Target flags are the contract.** `-mno-red-zone`, `-mcmodel=kernel`,
    `-fno-pic`, no stack protector. A component that does not accept these flags
    is not eligible for kernel linkage.

## 10. Staged language plan

The six groups the assignment asks for.

### Group 1: Supported today

- Rust: kernel and crates, freestanding, tested.
- PowerShell: build, test, verification scripts.
- Inline assembly through Rust `asm!`.

### Group 2: Can join the build now, host side only

- Python: optional extra automation. It adds a second host scripting language
  with no kernel benefit. Recommendation: allow it for one-off analysis, do not
  make it a build dependency.
- CMake, Make, MSBuild: not required. Do not add.
- Node.js, .NET, JDK: already installed, unrelated to NOVA binaries. Leave them
  alone.

No host-only addition is worth the maintenance cost today. The build works.

### Group 3: Compile for NOVA with limited extra infrastructure

These reach L-C with one toolchain install and a small build change.

1. **C** with clang (or `zig cc`). Needs a C front end and freestanding flags.
2. **C++** with the same front end and a restricted subset.
3. **Assembly** with GNU syntax through clang.
4. **Zig** as an alternative compiler, if chosen instead of clang.

Estimated build work: one new `build.rs`-free path, a `cc` invocation from a
PowerShell script or a small `just`-style wrapper, and a link check. Keep it
outside Cargo first, so Cargo remains the single source of truth for Rust.

### Group 4: Need a user-space runtime

- Lua (small C runtime, custom allocator).
- WebAssembly (interpreter, host ABI, fuel).
- MicroPython.
- QuickJS.
- TypeScript, through a JavaScript engine.

All need: memory management, a heap, syscalls or a host shim, and a process or
sandbox boundary.

### Group 5: Need substantial kernel or ABI work

- Go: runtime and `wasip1` only, or a full port.
- C#: .NET runtime port with a platform abstraction layer.
- Java: JVM port.
- Kotlin: JVM or Kotlin/Native port.
- Swift (full): runtime, reflection, ABI stability.
- Dynamic linking for any of the above.

### Group 6: Optional or experimental

- Zig as a second systems language.
- Swift Embedded.
- Kotlin/Native.
- GLSL, and any GPU shading work.
- Any proprietary or non-redistributable SDK.

## 11. Recommended adoption order

| Order | Language or format | Stage | Why this position |
| --- | --- | --- | --- |
| 1 | C (clang) + external assembly | L-C | The C ABI is the base of every driver port; cost is one tool download |
| 2 | C++ (restricted subset) | L-C | Reuses the same front end; needed for some ported drivers only |
| 3 | Allocator + `alloc` in Rust | L-B to L-C | Unlocks data structures, parsers and every later runtime |
| 4 | WebAssembly (wasmi, no_std) | L-C sandbox | One runtime serves many languages; strong isolation story |
| 5 | Lua | L-C sandbox | Small, MIT, easy to audit, good for configuration and plug-ins |
| 6 | User-space ELF loader and syscalls | L-D | The gate to all managed runtimes |
| 7 | MicroPython, QuickJS | L-D | Scripting with a real process boundary |
| 8 | Go (WASI), Swift, C#, Java, Kotlin | Far | Large runtime ports; only after the ABI and tooling are stable |

Reasoning for the first three:

- The kernel needs drivers more than it needs application languages. Drivers
  arrive as C.
- A language without an allocator is limited to fixed buffers. Every serious
  runtime needs memory. So the allocator comes before any interpreter.
- A sandboxed WebAssembly runtime gives more language reach per unit of work
  than any single language port.

What is deliberately *not* first: C#, Java, Go, Python, JavaScript. Each is a
runtime port measured in months, and each would be dead weight until user space
exists.

## 12. Required dependencies and infrastructure

| Stage | Dependency | Size of change | Licence | Notes |
| --- | --- | --- | --- | --- |
| C/C++ build | clang + lld (LLVM) or `zig cc` | one install, one script path | Apache-2.0 with LLVM exception / MIT | Build tool only; not shipped in the ISO |
| Assembly | clang integrated assembler | none extra | same | GNU syntax |
| Alternate assembler | nasm | one install | BSD-2-Clause | only if a port needs Intel syntax |
| Rust `alloc` | global allocator in the kernel | code + tests | NOVA (GPL-3.0-or-later) | needs physical memory first |
| WebAssembly | `wasmi` (no_std, fuel metering) or `wasm3` | one crate or one C vendor drop | MIT/Apache-2.0; wasm3 MIT | pin a version, vendor the source, record the checksum |
| Lua | Lua 5.4 source | vendor drop | MIT | custom allocator required |
| MicroPython | source | large vendor drop | MIT | later |
| QuickJS | source | vendor drop | MIT | later |
| Go | toolchain | large | BSD-3-Clause | no bare-metal target |
| C# | .NET runtime port | very large | MIT + Microsoft terms | not for NOVA binaries |
| Java | JVM port | very large | GPL-2.0 with Classpath Exception | licence interaction needs review |

Every vendor drop must go into `third-party/`, with the checksum, version,
licence text and duties recorded in [`third-party/INVENTORY.md`](../../third-party/INVENTORY.md).
No crate may be added to `Cargo.lock` without a recorded reason.

## 13. Estimated engineering complexity

Estimates assume one experienced developer and the current code base. They are
planning figures, not commitments.

| Work item | Estimate | Main risk |
| --- | --- | --- |
| clang install and freestanding flag set | 0.5 day | flag mistakes that produce code that faults |
| C function called from the kernel, verified by boot test | 1 to 3 days | ABI mismatch, stack alignment |
| C++ freestanding subset, one class, no runtime | 3 to 5 days | hidden runtime calls (`__cxa_*`) |
| External assembly file, one routine | 1 to 2 days | syntax and section placement |
| Global allocator + `alloc` in kernel | 5 to 10 days | needs memory map first; needs a heap design |
| TOML parser in `no_std` | 3 to 5 days | correctness and size limits |
| WebAssembly interpreter integration | 15 to 30 days | host ABI, memory limits, fuel, testing |
| Lua port with custom allocator | 10 to 20 days | C library shims |
| User-space ELF loader + syscalls + ring 3 | 30 to 60 days | security-critical; needs paging and scheduling |
| MicroPython or QuickJS on NOVA | 1 to 3 months each | runtime assumptions about POSIX |
| Go runtime on NOVA | 6 to 12 months | threads, signals, memory model |
| .NET or JVM on NOVA | 12+ months | platform layer, JIT, security model |

## 14. Security concerns

1. **C and C++ remove memory safety.** A driver bug becomes a kernel bug. Keep
   C code out of core paths and review every boundary.
2. **No exploit mitigations exist.** No stack protector in kernel code, no NX
   enforcement owned by NOVA, no W^X, no ASLR, no guard pages. Any interpreter
   must be sandboxed by construction, not by hardware.
3. **JIT needs W^X.** A JIT that writes code pages needs page permissions that
   NOVA does not control yet. Prefer interpreters (wasmi, wasm3, Lua, QuickJS
   interpreter mode) until paging is owned.
4. **Interpreter bugs are a new attack surface.** A malicious WebAssembly or
   script input must not be able to reach kernel memory. Linear memory bounds
   and fuel limits are mandatory, not optional.
5. **Supply chain.** Zero external crates today. Each new dependency is a
   review, a pin, a checksum and a licence entry. Do not add a dependency for a
   feature the standard library does not have but the project does not need.
6. **Host tools can mislead.** A compiler that runs on Windows says nothing
   about NOVA. Every claim of support needs a QEMU boot test.
7. **Debugging is weak.** Serial output only. A multi-language kernel makes
   debugging harder, not easier. Improve diagnostics before adding runtimes.
8. **Build reproducibility.** LLVM version changes code generation. Record the
   clang/LLVM version with the kernel hash.

## 15. Licensing concerns

The project is GPL-3.0-or-later. That decides what can be linked.

| Component | Licence | Position |
| --- | --- | --- |
| Rust toolchain, std, core | MIT/Apache-2.0 | fine; not shipped |
| clang, LLVM, lld | Apache-2.0 with LLVM exception | fine; build tool, not shipped |
| Zig | MIT | fine |
| wasmi | MIT/Apache-2.0 | fine; record the choice |
| wasm3 | MIT | fine |
| Lua | MIT | fine |
| MicroPython | MIT | fine |
| QuickJS | MIT | fine |
| Go runtime | BSD-3-Clause | fine, but the port is a research project |
| .NET runtime | MIT plus Microsoft redistribution terms | needs review before any binary ships |
| OpenJDK | GPL-2.0 with Classpath Exception | **needs legal review** before linking into a GPL-3.0 work |
| MSVC runtime libraries | Microsoft redistributable terms | Windows targets only; must not enter NOVA images |
| EDK II / OVMF | BSD-2-Clause-Patent | already recorded as an open item |
| Proprietary SDKs | varies | do not adopt without written permission |

Rules:

- Do not change the root licence or any legal text. This is an owner decision.
- A dependency with no licence file is not adopted.
- Attribution alone does not satisfy every licence. Add notices when code is
  distributed inside an image.
- OpenJDK's GPL-2.0-only-with-exception terms need legal review before a JVM is
  ever linked into NOVA. Record it; do not decide it here.

## 16. Concrete roadmap

Milestones are numbered L0 to L7 and are separate from the M0 to M16 system
milestones in [`ROADMAP.md`](../../ROADMAP.md). L0 and L1 can run in parallel
with M0.

| ID | Milestone | Entry criteria | Exit criteria | Work |
| --- | --- | --- | --- | --- |
| L0 | Toolchain inventory is repeatable | none | `scripts/Report-Toolchains.ps1` runs and lists every compiler, interpreter and linker with a version or a clear "missing" | script |
| L1 | C function linked into the kernel | L0, M0 | A C file compiled with freestanding flags is called from Rust, prints one serial line, and `Test-NOVA.ps1` passes with the new marker | 1 to 3 days |
| L2 | C++ subset linked into the kernel | L1 | One C++ class with no exceptions, no RTTI and no global constructors is used from Rust and verified by the boot test | 3 to 5 days |
| L3 | External assembly routine | L1 | One `.S` routine assembled by clang, linked, called, verified by serial output | 1 to 2 days |
| L4 | Kernel allocator and `alloc` | M1, M3 | `Box`, `Vec`, `String` work inside the kernel; a test proves no overlap with the frame allocator | 5 to 10 days |
| L5 | WebAssembly sandbox | L4, M2 | A tiny `.wasm` module runs with bounded memory and a fuel limit, returns a value to the kernel, and cannot read outside its memory | 15 to 30 days |
| L6 | Lua scripting surface | L4, L5 | A Lua script reads a TOML-derived configuration and reports a value through the host ABI | 10 to 20 days |
| L7 | User-space runtime host | M4, M14 | One interpreted language runs in its own process, with syscalls and no kernel memory access | 1 to 3 months |

L1 and L2 are the only milestones that change the kernel in this plan. L3 is a
build check. L4 onwards needs memory management that does not exist yet.

## 17. The first practical language integration milestone

**L1: a C function called from the Rust kernel, proven by the existing boot
test.**

Scope:

1. Install one C front end. Recommend clang/LLVM, because the LLVM back end and
   `rust-lld` are already present through the Rust toolchain. `zig cc` is an
   acceptable single-download alternative. Record the choice and the version.
2. Add `kernel/c/` with one file, for example `serial_probe.c`, exporting
   `void nova_c_probe(void)` that writes a fixed string to COM1.
3. Add build steps to `scripts/Build-NOVA.ps1` that compile it with
   `--target=x86_64-unknown-none -ffreestanding -fno-stack-protector
   -fno-pic -mno-red-zone -mcmodel=kernel -O2 -c` and pass the object to the
   kernel link. Keep the flags in one place, not duplicated.
4. Declare `extern "C" { fn nova_c_probe(); }` in the kernel and call it after
   the existing banner.
5. Extend `scripts/Test-NOVA.ps1` to require the new serial marker.

Acceptance criteria:

- `cargo fmt --all -- --check` passes.
- `cargo test --workspace --exclude nova-kernel` passes (106 tests).
- `scripts/Build-NOVA.ps1` produces a new ISO and checksum.
- `scripts/Test-NOVA.ps1` passes and the serial log shows the C marker after
  the existing banner.
- `llvm-nm` shows exactly one new exported symbol, `nova_c_probe`.
- The protected file `tools/limine/limine.c` is untouched, with the same
  checksum.
- No allocator, no libc, no new crate, no licence change.

Why this is the right first step:

- It proves the C ABI in the real kernel, not on Windows.
- It is small and reversible: one file, one function, one script change.
- It unlocks driver porting, which is the actual blocker for the rest of the
  system.
- It creates the build pattern that C++, assembly and Zig reuse.

What it explicitly does not do: no runtime, no user space, no dependency, no
language "support" claim beyond L-C.

## 18. Decisions that need owner approval

| ID | Decision | Recommendation |
| --- | --- | --- |
| B-1 | First C front end: clang/LLVM or Zig | clang, because LLVM and `rust-lld` are already installed |
| B-2 | May C enter the kernel under the L1 milestone | yes, one function, reviewed |
| B-3 | C++ subset rules (no exceptions, no RTTI, no global constructors) | adopt as a written rule before any C++ code |
| B-4 | Allocator design and heap placement | after M1 and M3; not now |
| B-5 | WebAssembly runtime choice (`wasmi` or `wasm3`) | `wasmi`, Rust and `no_std`, dual MIT/Apache-2.0 |
| B-6 | Whether a scripting surface ships in the first release | recommend no |
| B-7 | Per-file SPDX headers | separate decision; not part of this plan |
| B-8 | OpenJDK/.NET legal review before any runtime port | required before work starts |
| B-9 | Vendor or crate policy for third-party code | required before L5 |

## 19. Limits of this assessment

- The owner's catalogue document was not available. Section 7 covers the
  languages named in the assignment, not the catalogue's exact wording.
- No C, C++, Zig or Swift build was attempted. Those compilers are not
  installed, so their freestanding behaviour is documented from their official
  documentation, not measured here.
- No language was run on NOVA. Nothing in this document is a support claim.
- Estimates are planning figures, not measured durations.

## 20. Change log

| Date | Change |
| --- | --- |
| 2026-12-10 | Created. Records the language and toolchain inventory, the four support levels, per-language findings, the staged plan, the L0 to L7 roadmap and the L1 milestone proposal. |
