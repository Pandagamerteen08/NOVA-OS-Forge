# WebAssembly

## Language name

WebAssembly (including its text formats `.wat` and `.wast`).

## Current status

Not adopted. WebAssembly is a research candidate and future option only. No
WebAssembly runtime, compiler, host ABI, build integration or source exists in
NOVA.

## Intended role in NOVA

WebAssembly is a possible future portable sandboxed application or module
target after the native platform is stable. It is best understood as a portable
bytecode/instruction target rather than a general-purpose source language; the
text formats are still covered by this language page because they are listed in
`.gitattributes`. It is not a kernel, boot, driver, Terminal or current
user-space language.

## Required or optional

Optional future possibility, not required. Nothing in the current project
depends on WebAssembly.

## Toolchain and compiler requirements

No WebAssembly compiler, assembler, interpreter, JIT or validation tool is
installed, pinned or invoked. Adoption would require a pinned toolchain and
runtime, a defined module format/version, host ABI and memory model, plus
security and licence review.

## Build integration

There is no WebAssembly build integration or module loader. Cargo and the
shared Python tooling build the current repository. `.gitattributes` recognizes
`.wat` and `.wast` only for classification.

## Runtime requirements

None today. A future runtime would need explicit memory limits, execution fuel
or equivalent bounded execution, a host ABI, process/sandbox isolation and
validation before execution. No WebAssembly runtime exists in NOVA.

## Interoperability with other languages

No interoperability exists today. A future runtime would need an approved host
ABI and system-call mapping; it must not be linked into the kernel without a
separate architecture and security decision.

## Plugin integration

No plugin system exists. A future WebAssembly runtime could provide a module
boundary only after an approved plugin/sandbox design.

## Testing and validation

No WebAssembly tests exist because there is no implementation, compiler or
runtime. The repository's verification checks only that the classification
rules and documentation are present.

## Current limitations

No compiler, runtime, build integration or implementation exists. WebAssembly
is not a NOVA kernel, Terminal or host-tooling language. `.wat`/`.wast`
classification in `.gitattributes` does not mean NOVA supports WebAssembly.

## Upgrade criteria

Before WebAssembly can move beyond not adopted, NOVA needs a stable native
user-space ABI, an owner-approved sandbox/runtime architecture, a pinned
toolchain and runtime, bounded memory and execution policy, host API, security
review, host/QEMU tests, and updated documentation. No runtime should be added
merely for planning.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
