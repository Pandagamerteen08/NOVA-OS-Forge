# NOVA OS Graphics Architecture

## Goals

Separate the desktop compositor and applications from individual graphics
backends. Provide a firmware framebuffer path early and add accelerated
rendering only after native device support exists.

## Current implementation

What exists today, and nothing more:

- Linear framebuffer output through the Limine framebuffer request.
- A validated 32-bit RGB framebuffer, with checked pixel offsets.
- Software primitives, a 5x7 bitmap font and text measurement.
- A boot screen drawn by the kernel through the `nova-graphics` crate.
- Verified in QEMU after K1: the memory discovery lines appear on COM1 and the
  1024x768 boot screen is unchanged. A broken test-harness lifetime bug was
  found and fixed; it was not a rendering defect.

What does not exist: surfaces, back buffers, alpha blending, damage tracking,
multiple displays, rotation handling, a compositor, a window manager, any GPU
driver, and any graphics API backend. No Vulkan, OpenGL or OpenCL code exists.

Details and limits:
[`../audit/SUBSYSTEM-AUDIT-2026-12-10.md`](../audit/SUBSYSTEM-AUDIT-2026-12-10.md)
section 6, and [`../../crates/graphics/README.md`](../../crates/graphics/README.md).

## Planned technologies

None of the following is implemented.

- Firmware UEFI Graphics Output Protocol framebuffer for early display.
- Vulkan.
- OpenGL.
- OpenGL ES.
- OpenCL compute where appropriate.
- GLSL shader language.
- SPIR-V intermediate representation.
- Software rendering fallback.

EGL may be evaluated for suitable OpenGL/OpenGL ES context management.

The list above is a direction, not a backlog. The order in which these appear
depends on memory management, PCI enumeration and a working driver model.
See [`../../ROADMAP.md`](../../ROADMAP.md) section 9.
OpenXR and WebGPU are possible later research areas, not initial requirements.

## Architecture layers

1. Display discovery and mode setting.
2. GPU device discovery.
3. Memory allocation and mapping.
4. Command submission and synchronization.
5. Graphics API backend.
6. Compositor and window manager.
7. Desktop shell and applications.

## Vendor support

NVIDIA, AMD, and Intel GPUs are long-term targets. Each requires native driver
work, hardware-specific validation, and a supported graphics stack.

A Windows driver cannot simply be loaded as a NOVA driver. Existing open-source
driver projects may provide research material, but their kernel interfaces and
dependencies must be evaluated before reuse.

## Fallback

A software renderer or firmware framebuffer may provide limited display output
when accelerated graphics are unavailable. A fallback is not equivalent to
full GPU acceleration.

## Support claims

Do not claim Vulkan, OpenGL, OpenCL, or vendor GPU support merely because
headers, libraries, shader compilers, or directories exist. A working native
driver and validated backend are required.
