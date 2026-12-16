# Lua

## Language name

Lua.

## Current status

Not adopted. Lua is a future option only. No Lua interpreter, compiler, runtime,
build integration or source exists in NOVA.

## Intended role in NOVA

Lua is a possible future optional sandboxed scripting language. It is not a
kernel, boot, driver, Terminal, host-tooling or current user-space language.

## Required or optional

Optional future possibility, not required. The native Terminal has its own NOVA
command language and does not use Lua.

## Toolchain and compiler requirements

No Lua interpreter, compiler or library is installed, pinned or invoked.
Adoption would require a pinned Lua version, a host embedding policy, an
allocator interface and licence review.

## Build integration

There is no Lua build integration or interpreter embedding. Cargo and the
shared Python tooling build the current repository. `.gitattributes` recognizes
`.lua` only for classification.

## Runtime requirements

None today. A future Lua environment would need an approved interpreter,
allocator, sandbox, host API and user-space process boundary. No Lua runtime
exists in NOVA.

## Interoperability with other languages

No interoperability exists today. Embedding Lua into a Rust kernel or host
process would need a narrow approved API and memory-safety boundary; it must
not be assumed as a kernel scripting path.

## Plugin integration

No plugin system exists. A future Lua host API would require an explicit
plugin and sandbox design.

## Testing and validation

No Lua tests exist because there is no implementation, interpreter or build
integration. The repository's verification checks only that the classification
rule and documentation are present.

## Current limitations

No interpreter, compiler, runtime, build integration or implementation exists.
Lua is not a NOVA kernel, Terminal or host-tooling language.

## Upgrade criteria

Before Lua can move beyond not adopted, NOVA needs an approved sandboxed
scripting design, a user-space process and allocator model, host API, bounded
memory and execution limits, a pinned interpreter, security and licence review,
host/QEMU tests, and updated documentation.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
