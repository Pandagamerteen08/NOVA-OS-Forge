# WGSL

## Language name

WGSL (WebGPU Shading Language).

## Current status

Not adopted. WGSL is a future option only. No WGSL compiler, WebGPU runtime,
GPU backend, build integration or shader source exists in NOVA.

## Intended role in NOVA

WGSL is possible shader source for a future WebGPU or portable graphics path.
It is not used by the current firmware framebuffer display path, the kernel,
drivers, Terminal or host tooling.

## Required or optional

Optional future possibility, not required. NOVA's current display is a firmware
framebuffer and has no shader-capable GPU backend.

## Toolchain and compiler requirements

No WGSL compiler, WebGPU implementation, shader validator or graphics SDK is
installed, pinned or invoked. Adoption would require an approved WebGPU or
portable graphics decision, a pinned shader compiler/toolchain and licence
review.

## Build integration

There is no WGSL build integration or shader build step. Cargo and the shared
Python tooling build the current repository. `.gitattributes` recognizes
`.wgsl` only for classification.

## Runtime requirements

None today. A future shader path would need a GPU driver and graphics backend
that can compile and execute shaders, with vendor-neutral policy and a
firmware-framebuffer fallback. No WebGPU or shader runtime exists in NOVA.

## Interoperability with other languages

No interoperability exists today. Any future shader pipeline would interface
with Rust graphics code through an approved GPU API and shader format, not
through the kernel directly.

## Plugin integration

Not applicable. NOVA has no plugin system or shader extension mechanism.

## Testing and validation

No WGSL tests exist because there is no implementation, compiler or GPU
pipeline. The repository's verification checks only that the classification
rule and documentation are present.

## Current limitations

No compiler, WebGPU runtime, GPU backend, build integration or shader source
exists. WGSL is not used by the current framebuffer path. `.gitattributes`
classification is not support.

## Upgrade criteria

Before WGSL can move beyond not adopted, NOVA needs an approved vendor-neutral
GPU graphics architecture, a WebGPU or portable graphics decision, a pinned
shader compiler and validation path, runtime/runtime-library design, host/QEMU
or hardware evidence, security and licence review, and updated documentation.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
