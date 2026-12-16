# TypeScript

## Language name

TypeScript.

## Current status

Not adopted. TypeScript is a future option only. No TypeScript compiler,
JavaScript runtime, build integration or source exists in NOVA.

## Intended role in NOVA

TypeScript is a possible future language for applications or tooling. It is not
a kernel, boot, driver, Terminal, host-tooling or current user-space language.

## Required or optional

Optional future possibility, not required. Nothing in the current project
depends on TypeScript.

## Toolchain and compiler requirements

No TypeScript compiler, JavaScript engine or runtime is installed, pinned or
invoked. Adoption would require a pinned TypeScript toolchain, a JavaScript
runtime decision, host APIs, process isolation and licence review.

## Build integration

There is no TypeScript build integration or package manifest. Cargo and the
shared Python tooling build the current repository. `.gitattributes` recognizes
`.ts` and `.tsx` only for classification.

## Runtime requirements

None today. A future TypeScript user-space environment would need an approved
JavaScript engine/runtime, allocator, sandbox, process isolation, system APIs
and packaging. No TypeScript or JavaScript runtime exists in NOVA.

## Interoperability with other languages

No interoperability exists today. TypeScript would compile to JavaScript only
through a toolchain that does not exist here, and any future integration would
need an approved host API and system-call boundary.

## Plugin integration

Not applicable. NOVA has no plugin system or TypeScript host interface.

## Testing and validation

No TypeScript tests exist because there is no implementation, compiler or
runtime. The repository's verification checks only that the classification
rule and documentation are present.

## Current limitations

No compiler, JavaScript runtime, build integration or implementation exists.
TypeScript is not a NOVA kernel, Terminal or host-tooling language.

## Upgrade criteria

Before TypeScript can move beyond not adopted, NOVA needs a stable user-space
process model and ABI, an owner-approved JavaScript runtime and TypeScript
toolchain, sandbox and process isolation, host APIs, a pinned version, security
and licence review, host/QEMU tests, and updated documentation.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
