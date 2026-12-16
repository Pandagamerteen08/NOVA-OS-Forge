# C# (C Sharp)

## Language name

C# (C Sharp).

## Current status

Not adopted. C# is a future option only. No C# compiler, runtime, toolkit,
build integration or source exists in NOVA.

## Intended role in NOVA

C# is a possible future language for an SDK, desktop utilities, developer tools
or applications. It does not belong to the immediate kernel milestone sequence
and is not used for the kernel, boot path, drivers, Terminal or host tooling.

## Required or optional

Optional future possibility, not required. Nothing in the current project
depends on C#.

## Toolchain and compiler requirements

No C# compiler, runtime or toolkit is installed, pinned or invoked. Adoption
would require a compiler/toolchain decision, a runtime model and a UI/toolkit
decision, plus licence and supply-chain review. No .NET or other managed
runtime exists in NOVA.

## Build integration

There is no C# build integration or project file. Cargo and the shared Python
tooling build the current repository. `.gitattributes` recognizes `.cs` only
for classification.

## Runtime requirements

None today. A future C# user-space environment would need an approved runtime,
allocator, process isolation, system APIs and a UI/toolkit path. No managed
runtime exists inside NOVA.

## Interoperability with other languages

No interoperability exists today. A future integration would need an approved
system-call and host-API boundary rather than linking a managed runtime into the
kernel.

## Plugin integration

Not applicable. NOVA has no plugin system or C# host interface.

## Testing and validation

No C# tests exist because there is no C# implementation, compiler or runtime.
The repository's verification checks only that the classification rule and
documentation are present.

## Current limitations

No compiler, runtime, build integration or implementation exists. C# is not a
NOVA kernel, Terminal or host-tooling language.

## Upgrade criteria

Before C# can move beyond not adopted, NOVA needs a stable user-space process
model and ABI, an owner-approved runtime and UI/toolkit decision, a pinned
toolchain, an allocator and security model, defined interoperability and
packaging, host/QEMU tests, and updated documentation. No compiler or runtime
should be added merely for planning.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
