# NOVA OS Graphics Crate

`nova-graphics` is the drawing layer of NOVA OS. The kernel, the initial boot
presentation and future NOVA components share it, so that framebuffer code is
written once instead of being copied into each consumer.

The crate is `no_std`. It has no heap allocation, no external crate for
drawing and no dependency on the desktop environment. Its only dependency is
`nova-boot-protocol`, which defines the Limine structures it reads.

## Relationship with the kernel

The crate does not own memory and does not map anything. It receives the
framebuffer that the bootloader reported, validates the report, and writes
pixels into that region.

The kernel creates the display from the Limine framebuffer request, prints the
reported width, height, pitch and bits per pixel on COM1, renders the boot
screen, and continues booting even when initialization fails. A graphics
failure is reported on the COM1 serial port and never stops the boot sequence.
The kernel links this crate; it does not contain its own framebuffer code, and
the boot screen uses `draw_text_centered` instead of its own alignment math.

## Current backend

The backend is the linear framebuffer that Limine hands to the kernel. There is
no GPU driver, no acceleration, no double buffering, no window management and
no multi-display support. Only the first reported framebuffer is used.

## Supported pixel format

- 32 bits per pixel.
- RGB memory model (`FRAMEBUFFER_RGB`) only.
- Red, green and blue channel masks of 1 to 8 bits each, inside the 32-bit
  pixel and without overlap. The common 32-bit layouts, such as
  8/8/8 with 24 unused bits and 5/6/5 with 16 unused bits, are accepted.
- A framebuffer address that is not null and is 32-bit aligned.
- A pitch that is at least `width * 4`, is a multiple of four, and whose
  product with the height fits in `usize`.
- Width and height inside the supported coordinate range (`i32::MAX`).

Every other report is rejected with a `GraphicsError` value.

## Supported drawing operations

Implemented and tested:

- `draw_pixel`
- `clear`
- `fill_rect`
- `draw_rect` (one-pixel outline)
- `draw_horizontal_line`
- `draw_vertical_line`
- `draw_line` (integer Bresenham, clipped with Cohen-Sutherland)
- `draw_circle` (integer midpoint algorithm)
- `fill_circle` (integer midpoint algorithm with spans)
- `draw_char`
- `draw_text`
- `draw_text_centered`
- `measure_text`

`draw_text` is built on `draw_char`, and `draw_text_centered` is built on
`measure_text` and `draw_text`. A consumer that aligns text never repeats the
width arithmetic: it asks the crate for the metrics or uses the centred
helper.

Coordinates are signed. Everything is clipped against the display, so negative
coordinates, shapes that cross an edge, zero-sized shapes and extreme
coordinate values are safe. Framebuffer padding inside a row is never written.

## Text rendering

Text uses a built-in 5x7 bitmap font with 5x7 glyph cells, a one-pixel gap
between characters and a two-pixel gap between lines.

Implemented:

- Uppercase letters, digits, and the characters `:`, `-`, `.`, `/`, `_` and
  space.
- Lowercase input folds to uppercase glyphs.
- `\n` starts a new line at the original left edge.
- `\r` is ignored by drawing and by measurement, so both agree.
- Integer scaling from 1 upward; a scale of zero is treated as one.
- Clipping at all four screen edges.
- `measure_text` returns the width, height and line count of a text block.
- `draw_char` draws one glyph, including the fallback glyph.
- `draw_text_centered` centres a whole text block on the display and returns
  its metrics.

Limitations:

- No lowercase glyphs, no accented characters, no Unicode font engine.
- Characters without a glyph render as a question mark.
- No word wrapping, kerning, anti-aliasing or variable-width font.
- Text is drawn with an opaque color only; there is no alpha blending.

## Initialization requirements

1. Limine must return a framebuffer response for a 32-bit RGB framebuffer.
2. The framebuffer must stay mapped and writable while the display is in use.
3. `Display::from_limine` is `unsafe`, because it reads bootloader memory
   through raw pointers.

## Memory safety assumptions

The crate validates everything that software can validate: null responses,
null framebuffer arrays, null entries, zero dimensions, unsupported formats
and memory models, invalid masks, overlapping masks, short or unaligned pitch,
null or misaligned addresses, and size overflow.

Every write also passes a checked pixel-offset calculation
(`Framebuffer::checked_offset`). The offset is `y * pitch + x * 4` computed
with `checked_mul` and `checked_add`, and a row fill checks the end of its
span the same way. An offset that would overflow `usize`, or a pixel outside
the visible area, is dropped instead of written. Drawing operations therefore
cannot leave the reported region, cannot touch row padding, and cannot depend
on a caller-side bound check.

These checks cannot prove that a hardware address is mapped, that it is
writable, or that the reported geometry matches the real device. The Limine
boot protocol and the kernel memory map own that guarantee. Until the kernel
installs its own page tables, the framebuffer relies on the mappings that the
bootloader leaves active. The `Display` type documents this contract.

## Current limitations

- Software rendering only; no GPU backend.
- One framebuffer, one display.
- No alpha blending, no image blitting, no clipping regions, no double buffer.
- Circles do not use anti-aliasing. A circle whose radius is larger than the
  display width plus height is skipped, because it cannot be recognized as a
  circle on that display and the cost would grow with the radius.
- Line clipping uses a bounded iteration count; degenerate input falls back to
  clamped endpoints, and every write stays inside the display.
- Text rendering is limited to the built-in 5x7 font.

## Future direction

The framebuffer backend is the first backend, not the final one. Later work may
add:

- A backend trait so the drawing API can target other surfaces.
- Device discovery through PCI enumeration and the device manager.
- Native display drivers and display controller support.
- GPU command submission and acceleration, with the software backend kept as a
  fallback.

None of these exist today. The HAL, driver and device-manager crates are still
scaffolds, and this crate does not depend on them.

## Testing

`cargo test -p nova-graphics` runs the host-side test suite. The tests build
in-memory framebuffers, draw into them, read the pixels back and compare exact
values. They also place guard words after the reported framebuffer region to
prove that no drawing operation writes outside it. Rejected initialization
reports are covered as well: missing and empty responses, null entries, zero
dimensions, unsupported formats and memory models, short or unaligned pitch,
null or misaligned addresses, invalid or overlapping masks, and size and
offset overflow. The tests do not touch physical display hardware.
