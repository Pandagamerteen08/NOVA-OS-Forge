# NOVA OS Graphics Architecture

## Goals

Separate the desktop compositor and applications from individual graphics
backends. Provide a firmware framebuffer path early and add accelerated
rendering only after native device support exists.

## Planned technologies

- Firmware UEFI Graphics Output Protocol framebuffer for early display.
- Vulkan.
- OpenGL.
- OpenGL ES.
- OpenCL compute where appropriate.
- GLSL shader language.
- SPIR-V intermediate representation.
- Software rendering fallback.

EGL may be evaluated for suitable OpenGL/OpenGL ES context management.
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