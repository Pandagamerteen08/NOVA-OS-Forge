# Go

## Language name

Go.

## Current status

Not adopted. Go is a future option only. No Go compiler, runtime, build
integration or source exists in NOVA.

## Intended role in NOVA

Go is a possible future language for host-side tools, networking utilities or
selected standalone services. It is not a kernel, boot, driver, Terminal or
current host-tooling language; current host tooling is Python, PowerShell and
shell, and kernel code is Rust.

## Required or optional

Optional future possibility, not required. Nothing in the current project
depends on Go.

## Toolchain and compiler requirements

No Go toolchain is installed, pinned or invoked. Adoption would require a
pinned Go toolchain, target platform decision, dependency and licence review,
and a concrete tool or service that Rust or Python does not serve well.

## Build integration

There is no Go build integration. Cargo and the shared Python tooling build the
current repository. `.gitattributes` recognizes `.go` only for classification.

## Runtime requirements

None today. A future Go host tool would run on the development host; a
user-space service would require an approved runtime/process model and system
APIs. No Go runtime exists in NOVA.

## Interoperability with other languages

No interoperability exists today. Future host tools could exchange files and
standard formats with the existing Python/Rust tooling, but no FFI, shared
runtime or kernel boundary is defined.

## Plugin integration

Not applicable. NOVA has no plugin system or Go extension interface.

## Testing and validation

No Go tests exist because there is no Go implementation or build integration.
The repository's verification checks only that the classification rule and
documentation are present.

## Current limitations

No compiler, runtime, build integration or implementation exists. Go is not a
NOVA kernel, Terminal or current tooling language.

## Upgrade criteria

Before Go can move beyond not adopted, NOVA needs a concrete tool or service
that the existing languages do not serve well, owner approval, a pinned
toolchain, dependency/licence review, host testing or an approved runtime
model, and documentation updates. Go must not become a kernel dependency.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
