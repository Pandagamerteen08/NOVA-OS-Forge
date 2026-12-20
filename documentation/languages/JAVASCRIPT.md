# JavaScript

## Language name

JavaScript.

## Current status

Not adopted. JavaScript is a future option only. No JavaScript engine,
compiler/toolchain, runtime, build integration or source exists in NOVA.

## Intended role in NOVA

JavaScript is a possible future language for applications or tooling. It is not
a kernel, boot, driver, Terminal, host-tooling or current user-space language.

## Required or optional

Optional future possibility, not required. Nothing in the current project
depends on JavaScript.

## Toolchain and compiler requirements

No JavaScript engine, package manager or runtime is installed, pinned or
invoked. Adoption would require a pinned engine/toolchain, host API, process
integration and licence review.

## Build integration

There is no JavaScript build integration or package manifest. Cargo and the
shared Python tooling build the current repository. `.gitattributes` recognizes
JavaScript extensions (`.js`, `.jsx`, `.mjs`, `.cjs`) only for classification.

## Runtime requirements

None today. A future JavaScript user-space environment would need an approved
engine, allocator, sandbox, process isolation, system APIs and packaging. No
JavaScript runtime exists in NOVA.

## Interoperability with other languages

No interoperability exists today. A future integration would need an approved
host API and system-call boundary rather than embedding an engine in the
kernel.

## Plugin integration

Not applicable. NOVA has no plugin system or JavaScript host interface.

## Testing and validation

No JavaScript tests exist because there is no implementation, engine or build
integration. The repository's verification checks only that the classification
rule and documentation are present.

## Current limitations

No engine, compiler/toolchain, runtime, build integration or implementation
exists. JavaScript is not a NOVA kernel, Terminal or host-tooling language.

## Upgrade criteria

Before JavaScript can move beyond not adopted, NOVA needs a stable user-space
process model and ABI, an owner-approved engine and toolchain, sandbox and
process isolation, host APIs, a pinned version, security and licence review,
host/QEMU tests, and updated documentation.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
