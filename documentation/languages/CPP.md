# C++

## Language name

C++.

## Current status

Under evaluation for conditional interoperability. C++ is not adopted as a NOVA
implementation language. NOVA has no C++ source, C++ compiler configuration or
build integration today.

## Intended role in NOVA

C++ is a possible choice for selected libraries, graphics components, vendor
integrations or native components if a concrete need appears. It is not a
required foundation for the kernel, boot path, drivers, Terminal, host tooling
or future application runtime.

## Required or optional

Optional. C++ is not required by the current build or runtime. Adoption would
need a demonstrated need and an owner-approved decision.

## Toolchain and compiler requirements

No C++ compiler, standard library policy or runtime is pinned or invoked by the
NOVA build. Adoption would need a pinned freestanding-capable compiler,
documented target flags, ABI, symbol naming, link behavior and licence review.
Any C++ runtime policy must be explicit.

## Build integration

There is no C++ build integration. Cargo builds the Rust workspace and kernels.
`.gitattributes` classifies common C++ extensions for potential future source,
but that recognition is classification only and does not add a build step or
support. `.hpp`, `.hh` and `.hxx` headers map to C++ classification while `.h`
maps to C; headers are interfaces, not a separate language category. Header
classification must be handled explicitly if C++ is ever adopted.

## Runtime requirements

None today. A future freestanding C++ component must not assume a hosted
standard library, global constructors, TLS, RTTI, exceptions or unwinding
across the kernel boundary. Hidden runtime initialization and unowned
allocation are not acceptable without an approved runtime policy.

## Interoperability with other languages

No linked C++ component exists today. Future integration must use a narrow C
ABI boundary and `#[repr(C)]` data layouts where it meets Rust or C, and must
prevent C++ exceptions or language unwinding from crossing that boundary.

## Plugin integration

Not applicable. NOVA has no plugin system or C++ extension ABI.

## Testing and validation

No NOVA C++ tests exist today. Adoption requires host tests, symbol/link checks,
runtime-policy checks, QEMU/OVMF evidence and licence/notice review. Installed
host compilers are not project dependencies and are not evidence of support.

## Current limitations

No compiler, build integration, runtime policy or implementation exists.
`.gitattributes` recognition of C++ extensions is classification only, and no
C++ component is present in the repository.

## Upgrade criteria

Before adopting C++, NOVA needs a demonstrated component that Rust does not
serve well, owner approval, a pinned freestanding compiler, a restricted
runtime policy (no exceptions, RTTI or hidden runtime across the boundary),
documented target flags/ABI/symbols/link behavior, licence review, third-party
inventory updates, host tests, QEMU/OVMF evidence and updated documentation.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
