# C

## Language name

C.

## Current status

Under evaluation for conditional interoperability. C is not adopted as a NOVA
implementation language. NOVA has no C source, C compiler configuration or
build integration today. The vendored `tools/limine/limine.c` file is Limine
third-party source, is excluded from NOVA language statistics in
`.gitattributes`, and is not a NOVA C integration.

## Intended role in NOVA

C is a possible compatibility choice for firmware interfaces, low-level
interoperability, selected third-party libraries or components where Rust is
not the best fit. It is not a required foundation for the current kernel, boot
path, drivers, Terminal or host tooling.

## Required or optional

Optional. C is not required by the current build or runtime. Adoption would
need a concrete component and an owner-approved decision.

## Toolchain and compiler requirements

No C compiler is pinned, required or invoked by the NOVA build. Before adoption,
NOVA would need to select and pin a freestanding-capable C compiler and document
target flags, ABI, symbol naming, link behavior, startup code and licences. An
installed host compiler does not make C a project dependency.

## Build integration

There is no C build integration. Cargo builds the Rust workspace and kernels;
the vendored Limine source is not built by the NOVA build. `.gitattributes`
classifies `.c` and `.h` files for potential genuine NOVA C source, but that
classification does not add a compiler step or mean C is supported.

## Runtime requirements

None today. Any future freestanding C component would have to avoid an assumed
host libc, hidden runtime initialization, exceptions from other languages and
unowned allocation, and would need explicit allocator and error-handling
interfaces. C++ exceptions and unwinding must not cross a C boundary.

## Interoperability with other languages

NOVA's syscall ABI uses bounded integer and `#[repr(C)]` records, and Rust can
call a C ABI boundary if one is approved. No such linked C component exists
today. Any future integration must define narrow C ABI boundaries and review
calling conventions and ABI compatibility before linking.

## Plugin integration

Not applicable. NOVA has no plugin system, and no C plugin ABI exists.

## Testing and validation

There are no NOVA C tests today because there is no NOVA C component. Adoption
requires host tests, symbol and link checks, QEMU/OVMF tests and licence/notice
review. Existing Limine third-party material is not evidence of C support.

## Current limitations

No C compiler, build integration, runtime policy or implementation exists.
Vendored Limine C is third-party code and is excluded from language statistics;
`.gitattributes` recognition of `.c`/`.h` is classification only. There is no
libc, general foreign-function runtime or C-based driver framework in NOVA.

## Upgrade criteria

Before changing the status from under evaluation to an adopted language, NOVA
needs a concrete component that justifies C, owner approval, a pinned
freestanding compiler, documented flags/ABI/symbols/link behavior, a restricted
runtime and licence review, explicit allocator/error interfaces, third-party
inventory updates, host tests, QEMU/OVMF evidence and updated documentation.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
