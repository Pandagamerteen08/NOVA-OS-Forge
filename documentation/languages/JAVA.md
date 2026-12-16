# Java

## Language name

Java.

## Current status

Not adopted. Java is a future option only. No Java compiler, JVM, build
integration or source exists in NOVA.

## Intended role in NOVA

Java is a possible future language for an application ecosystem. It is not a
kernel, boot, driver, Terminal, host-tooling or current user-space language.

## Required or optional

Optional future possibility, not required. Nothing in the current project
depends on Java.

## Toolchain and compiler requirements

No JDK, JVM or Java compiler is installed, pinned or invoked. Adoption would
require a JVM runtime decision, a pinned compiler/toolchain, system API design,
process isolation and licence review.

## Build integration

There is no Java build integration or project file. Cargo and the shared
Python tooling build the current repository. `.gitattributes` recognizes
`.java` only for classification.

## Runtime requirements

None today. A future Java user-space environment would need an approved JVM,
allocator, process isolation, system APIs and packaging. No JVM exists in NOVA.

## Interoperability with other languages

No interoperability exists today. A future integration would need an approved
system-call, host-API and runtime boundary rather than linking a JVM into the
kernel.

## Plugin integration

Not applicable. NOVA has no plugin system or Java host interface.

## Testing and validation

No Java tests exist because there is no Java implementation, compiler or
runtime. The repository's verification checks only that the classification
rule and documentation are present.

## Current limitations

No compiler, runtime, build integration or implementation exists. Java is not
a NOVA kernel, Terminal or host-tooling language.

## Upgrade criteria

Before Java can move beyond not adopted, NOVA needs a stable user-space
process model and ABI, an owner-approved JVM runtime, system APIs, a process
isolation model, a pinned toolchain, security and licence review, host/QEMU
tests, and updated documentation.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
