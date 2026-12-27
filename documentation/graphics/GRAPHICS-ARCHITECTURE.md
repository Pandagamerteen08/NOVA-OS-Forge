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
- Framebuffer validation rejects null responses, missing framebuffer entries,
  zero dimensions, non-32-bit or non-RGB formats, invalid channel masks,
  misaligned addresses, undersized pitch and overflowing geometry.
- Drawing clips every primitive to the visible width and height. It never
  writes pitch padding or bytes outside `pitch * height`. Host tests append
  guard words to catch out-of-region writes.
- The kernel initializes the display after the CR3 switch and after the
  controlled K4.4 interrupt test. The current boot test saw the 1024x768
  framebuffer, completed rendering and reported `[GRAPHICS] NOVA screen
  rendered.` in QEMU.
- A host test covers a null Limine response. The old code called `as_ref` on
  null before checking it; that undefined behaviour is fixed.
- For the native Terminal, `kernel/src/display_service.rs` owns the live
  `Display` and a generic bounded surface/present boundary
  (`SYS_SURFACE_INFO` = 10, `SYS_SURFACE_PRESENT` = 11 and `SYS_KEY_READ` = 12
  in ABI `0x0410`; the same ABI also adds read-only system, memory, process and
  uptime calls 13-16). Terminal supplies canonical XRGB8888 pixels in rectangles
  of at most 16,384 pixels; the kernel validates format, geometry, bounds, flags
  and user buffers, and copies pixels into the framebuffer. Ring 3 never
  receives framebuffer memory or device registers. `kernel/build.rs` also builds
  a Spleen 8x16 ASCII glyph table for the Terminal. See
  [TERMINAL-IMPLEMENTATION](../terminal/TERMINAL-IMPLEMENTATION.md).

![Conceptual display ownership diagram](../../media/diagrams/graphics/display-ownership.svg)

*Conceptual diagram of the kernel-owned display surface, single-owner present check and the Terminal's bounded presentation path. It is not a screenshot.*

The graphical foundation now also includes the trusted ring-3 display service
(`services/display`), the host-tested software compositor and window manager
(`crates/compositor`), bounded shared-memory surface objects
(`SYS_SHARED_SURFACE_*` in ABI `0x0410`), window create/map/unmap/configure/
commit/close with stacking, clipping, focus routing and damaged-rectangle
presentation, and the two-window graphical test application under `tests/apps`.
The `window` and `ui` runtime acceptance scenarios exercise two clients,
resize/move/focus/input, timer redraw and clean close on QEMU/OVMF. The
semantic accessibility layer in `crates/ui` is window-level only.

What does not exist: GPU drivers or acceleration, Vulkan/OpenGL/OpenCL,
multiple displays, runtime modesetting, rotation, mixed-DPI scaling validation,
compositor crash recovery, accessibility tree delivery over IPC, and the
desktop shell (taskbar, launcher, panels, workspaces). The firmware linear
framebuffer is the only output backend; no hardware cursor exists.

Details and limits: [`../../PROJECT-STATUS.md`](../../PROJECT-STATUS.md) and
the `nova-graphics` public API.

## Planned technologies

Not implemented (planned or research only):

- Vulkan.
- OpenGL.
- OpenGL ES.
- OpenCL compute where appropriate.
- GLSL shader language.
- SPIR-V intermediate representation.

The Limine linear framebuffer and the software 2D compositor are implemented.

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

[Back to top](#nova-os-graphics-architecture)
