# NOVA OS Language and Toolchain Plan

**Status:** Working language policy and staged adoption plan
**Last updated:** 2026-12-10

## 1. Purpose

This document defines which languages NOVA uses now, which may be useful later, and the conditions for introducing them. The goal is not to maximize the number of languages. Every additional language adds compiler, build, debugging, ABI, security, licensing and maintenance costs.

## 2. Core policy

The current kernel language set is **Rust and x86-64 assembly**.

- Rust implements kernel logic, data structures, memory management, hardware abstractions, drivers and system services where technically appropriate.
- x86-64 assembly is used for CPU entry, exception entry, context switching and processor operations that require architecture-specific instructions or exact control of machine state.
- Assembly may be embedded through Rust `asm!` or `global_asm!`; a separate assembler or standalone assembly source file is not automatically required.
- PowerShell remains the host-side language for the existing Windows build, test and repository scripts.
- C and C++ are optional interoperability choices. Neither is a required foundation for the current kernel.
- The kernel must not depend on a managed runtime.

Language is selected per component. There are no quotas and no promise that every conceivable language will be supported.

## 3. Current languages and roles

| Language | Current role | Status |
| --- | --- | --- |
| Rust | Kernel and implemented Rust crates | In use |
| x86-64 assembly | Architecture-specific instructions and entry code, including assembly embedded in Rust | In use as needed |
| PowerShell | Windows build, test, environment and verification scripts | In use |

The repository's third-party Limine source includes C, but that does not mean NOVA compiles or owns that C code. Protected third-party code must not be counted as a NOVA kernel language integration.

## 4. Conditional future languages

| Language | Possible use | Gate before adoption |
| --- | --- | --- |
| C | Existing low-level interfaces, firmware tables or mature libraries | A real reuse/interoperability need, ABI and licence review |
| C++ | Selected vendor integrations or components with a compelling technical case | Demonstrated need, restricted runtime policy, ABI and licence review |
| C# | SDK, desktop utilities or developer tools | Stable user-space process model, runtime and UI/toolkit decision |
| GLSL | Shader source for a future graphics backend | GPU backend, shader compiler/toolchain and API decision |
| Lua | Small configuration or application scripting surface | Allocator, host API, sandbox and user-space boundary |
| WebAssembly | Portable sandboxed application/module format | Memory limits, execution fuel, host ABI and runtime |
| Python | Optional host-side research or automation | Must remain optional and must not become a kernel build dependency |
| JavaScript / TypeScript | Possible user-space applications or tooling | JavaScript engine port or host runtime, process isolation and APIs |
| Java / Kotlin / Go / Swift | Possible future application ecosystems | Specific product need and substantial runtime/toolchain evaluation |

These are possibilities, not commitments. They do not belong in the immediate kernel milestone sequence.

## 5. Why Rust and assembly are enough now

The current work involves descriptor tables, CPU exception entry, memory management, PCI discovery and the driver foundation. Rust can implement the data structures, validation, resource ownership and most privileged interfaces. Assembly is available for the small number of operations that require exact register, stack or control-transfer behaviour.

Adding C or C++ now would not make GDT, TSS, IDT, memory management or PCI discovery inherently more correct. It would add another compiler and ABI surface before a real need exists.

## 6. Assembly policy

Use assembly only where it provides a necessary capability:

- Boot and CPU entry.
- Exception and interrupt entry/return.
- Context switching.
- Architecture-specific register access or control instructions.
- Small routines where compiler-generated code cannot meet a documented requirement.

Prefer Rust wrappers around privileged operations so the rest of the kernel does not depend on raw assembly details. Document register inputs/outputs, clobbers, stack alignment, calling convention, interrupt state and safety invariants.

Do not add NASM or another standalone assembler unless a concrete source or toolchain requirement calls for it. Rust's compiler toolchain already supports inline and global assembly.

## 7. C and C++ integration rules if needed later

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

A compiler being available does not make the language a project dependency.

## 8. Configuration and build formats

These are not programming languages:

| Format | Use |
| --- | --- |
| TOML | Cargo, Rust toolchain and project configuration |
| JSON | Machine-readable data and editor configuration |
| YAML | CI workflow configuration |
| Linker script | Kernel link layout |
| Limine configuration | Bootloader configuration |
| PowerShell scripts | Host automation code, not a data format |

Use a single format per job where possible. Any format parsed in the kernel needs strict size limits, validation and tests.

## 9. Adoption sequence

| Stage | Work | Status |
| --- | --- | --- |
| L0 | Maintain a read-only toolchain inventory | Existing |
| L1 | Complete K2 CPU and exception foundation using Rust and assembly | Current engineering work |
| L2 | Implement physical and virtual memory foundations in Rust | Next |
| L3 | ACPI and PCI discovery in Rust | Planned |
| L4 | Native driver/resource framework in Rust | Planned |
| L5 | Evaluate a C or C++ integration only if a real driver/library requires it | Conditional |
| L6 | Evaluate shader tooling when GPU backend work is justified | Later |
| L7 | Evaluate application runtimes after user space and ABI exist | Long-term |

The previous proposal to make a C function-link test the next language milestone is withdrawn. It is not a prerequisite for K2, memory management or PCI discovery.

## 10. Toolchain rules

- Keep the current Rust toolchain as the kernel compiler.
- Keep Cargo as the Rust workspace build system.
- Keep PowerShell for the current Windows workflow.
- Do not install a C/C++ compiler, standalone assembler, managed runtime or shader toolchain without a concrete milestone and owner approval.
- Pin versions for any new compiler or dependency.
- Record exact target flags and reproducible build steps.
- Review every third-party dependency and its licence before adoption.

## 11. Decision summary

**Approved working direction:** Rust and x86-64 assembly for the current kernel; PowerShell for existing host scripts.

**Not currently required:** C, C++, C#, Python, Lua, WebAssembly, GLSL, JavaScript, Java, Kotlin, Go or Swift as kernel languages.

**Future flexibility:** C/C++ interoperability and additional application or shader languages remain possible when a subsystem justifies them. No broad language ecosystem is promised before NOVA has a stable user-space ABI, runtime model and application architecture.
