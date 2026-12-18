# x86-64 Assembly

## Language name

x86-64 Assembly (assembly source embedded in Rust as `asm!` and
`global_asm!`).

## Current status

Implemented and supported for x86-64 inline and global assembly inside Rust
source files. Standalone assembly source files (`.s`, `.S`, `.asm`, `.nasm`)
are classification only in `.gitattributes` and are not adopted. No standalone
assembler is part of the NOVA build.

## Intended role in NOVA

Assembly handles architecture-specific low-level operations: boot and entry
stubs, exception, interrupt and syscall entry, context switching, privileged
register or control instructions, and small routines that compiler output
cannot satisfy. It is the architecture companion to Rust, not a general
application language.

## Required or optional

Required internally for the current x86-64 low-level kernel paths. Standalone
assembly source is optional in principle but not adopted; no requirement
currently justifies a separate assembler source file.

## Toolchain and compiler requirements

The current forms use the Rust compiler's integrated assembler through `asm!`
and `global_asm!`; no NASM, GNU `as` invocation or separate assembler step is
needed. Any future standalone assembly requires an explicitly pinned assembler,
documented syntax (`.s`, `.S`, `.asm` and `.nasm` do not select one
automatically), target flags and ABI review.

## Build integration

Assembly lives inside compiled `.rs` files and is built by Cargo with the Rust
target. `.gitattributes` recognizes standalone assembly extensions only for
language classification and possible future ports; it does not add a build
step. Other architectures are not implemented.

## Runtime requirements

No runtime or library is required. Assembly runs directly on the x86-64 CPU
and must obey the NOVA syscall frame format, the kernel's interrupt-frame
layout, ABI register conventions and the target's privilege and stack rules.

## Interoperability with other languages

Assembly interoperates directly with Rust functions and `#[repr(C)]`/syscall
frame layouts. It has no C or C++ integration today. A future port or foreign
boundary must document calling conventions, register preservation, stack
alignment and clobber rules.

## Plugin integration

Not applicable. There is no plugin or loadable module interface for assembly
code.

## Testing and validation

Assembly paths are exercised by the freestanding build, Clippy/format checks,
syscall and exception tests, concurrent user preemption tests and the
seven-test QEMU/OVMF suite. Because there are no standalone assembly source
files, there is no standalone assembler test. See the
[testing strategy](../testing/TESTING-STRATEGY.md).

## Current limitations

Only x86-64 is supported. No AArch64 or RISC-V port exists. Standalone assembly
source is not used and its syntax/toolchain is not selected. `.gitattributes`
recognition of `.s`, `.S`, `.asm` and `.nasm` is classification only and does
not mean NOVA supports those formats.

## Upgrade criteria

The inline/global assembly role is already supported. Adding standalone
assembly source or another architecture requires an approved port or concrete
requirement, a documented assembler and syntax, target flags, ABI and register
rules, updated build integration, host/QEMU tests, and updates to this page and
`.gitattributes`. No standalone assembler or port should be added merely to
change language statistics.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
