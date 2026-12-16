# HLSL

## Language name

HLSL (High Level Shading Language).

## Current status

Not adopted. HLSL is a future option only. No HLSL compiler, shader pipeline,
Direct3D backend, runtime, build integration or shader source exists in NOVA.

## Intended role in NOVA

HLSL is possible shader source for a future graphics backend that selects it,
commonly Direct3D-oriented and usable in other graphics toolchains. It is not
used by the current firmware framebuffer display path, the kernel, drivers,
Terminal or host tooling. DirectX is a graphics API/technology family, not a
programming language; Direct3D is its graphics API.

## Required or optional

Optional future possibility, not required. NOVA's current display is a firmware
framebuffer and has no shader-capable GPU backend.

## Toolchain and compiler requirements

No HLSL compiler, DirectX SDK, shader validator, SPIR-V toolchain or graphics
SDK is installed, pinned or invoked. Adoption would require an approved
graphics backend and API, a pinned shader compiler/toolchain and licence review.

## Build integration

There is no HLSL build integration or shader build step. Cargo and the shared
Python tooling build the current repository. `.gitattributes` recognizes
`.hlsl` and `.hlsli` only for classification.

## Runtime requirements

None today. A future shader path would need a GPU driver and graphics backend
that can compile and execute shaders, with vendor-neutral policy and a
firmware-framebuffer fallback. No such runtime exists in NOVA.

## Interoperability with other languages

No interoperability exists today. Any future shader pipeline would interface
with Rust graphics code through an approved GPU API and shader format, not
through the kernel directly.

## Plugin integration

Not applicable. NOVA has no plugin system or shader extension mechanism.

## Testing and validation

No HLSL tests exist because there is no implementation, compiler or GPU
pipeline. The repository's verification checks only that the classification
rules and documentation are present.

## Current limitations

No compiler, shader pipeline, GPU backend, runtime, build integration or shader
source exists. HLSL is not used by the current framebuffer path. `.gitattributes`
classification is not support.

## Upgrade criteria

Before HLSL can move beyond not adopted, NOVA needs an approved vendor-neutral
GPU graphics architecture, a graphics API decision that selects HLSL, a pinned
shader compiler and validation path, runtime/runtime-library design,
host/QEMU or hardware evidence, security and licence review, and updated
documentation.

[Language index](README.md) · [Language and toolchain plan](../development/LANGUAGE-AND-TOOLCHAIN-PLAN.md)
