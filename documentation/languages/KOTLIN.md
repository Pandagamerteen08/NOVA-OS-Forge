# Kotlin

## Language name

Kotlin.

## Current status

Not adopted. Kotlin is a future option only. No Kotlin compiler, runtime,
build integration or source exists in NOVA.

## Intended role in NOVA

Kotlin is a possible future language for an application ecosystem. It is not a
kernel, boot, driver, Terminal, host-tooling or current user-space language.

## Required or optional

Optional future possibility, not required. Nothing in the current project
depends on Kotlin.

## Toolchain and compiler requirements

No Kotlin compiler, JVM or native Kotlin toolchain is installed, pinned or
invoked. Adoption would require a JVM or native runtime decision, a pinned
compiler/toolchain, system API design, process isolation and licence review.

## Build integration

There is no Kotlin build integration or project file. Cargo and the shared
Python tooling build the current repository. `.gitattributes` recognizes `.kt`
and `.kts` only for classification.

## Runtime requirements

None today. A future Kotlin user-space environment would need an approved JVM
or native runtime, allocator, process isolation, system APIs and packaging. No
JVM or Kotlin runtime exists in NOVA.

## Interoperability with other languages

No interoperability exists today. A future integration would need an approved
system-call, host-API and runtime boundary rather than linking a managed
runtime into the kernel.

## Plugin integration

Not applicable. NOVA has no plugin system or Kotlin host interface.

## Testing and validation

No Kotlin tests exist because there is no Kotlin implementation, compiler or
runtime. The repository's verification checks only that the classification
rule and documentation are present.

## Current limitations

No compiler, runtime, build integration or implementation exists. Kotlin is
not a NOVA kernel, Terminal or host-tooling language.

## Upgrade criteria

Before Kotlin can move beyond not adopted, NOVA needs a stable user-space
process model and ABI, an owner-approved JVM or native runtime, system APIs, a
process isolation model, a pinned toolchain, security and licence review,
host/QEMU tests, and updated documentation.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
