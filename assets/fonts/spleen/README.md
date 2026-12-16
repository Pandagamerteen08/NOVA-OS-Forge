# Spleen 8x16

Spleen is a monospaced bitmap font by Frederic Cambus.

- Upstream: [https://github.com/fcambus/spleen](https://github.com/fcambus/spleen)
- Version: 2.3.0 (`spleen-8x16.bdf`, updated 2026-11-30)
- Licence: BSD-2-Clause (see `LICENSE`)
- Attribution: Copyright (c) 2018-2026, Frederic Cambus
- Authors: see `AUTHORS`

NOVA uses the printable ASCII glyphs (U+0020 to U+007E) from
`spleen-8x16.bdf` in the native Terminal. The full BDF is stored here so the
generated glyph table can be reproduced and audited.

## Glyph layout

Each glyph cell is 8 pixels wide and 16 pixels high. Every row is one byte;
the most significant bit is the leftmost pixel. The rows are stored from top
to bottom, exactly as the BDF `BITMAP` rows. Bytes outside printable ASCII
use the `?` (0x3F) glyph.

## Reproducible conversion

The committed table `crates/terminal/src/font.rs` contains the `BITMAP` rows
for encodings 32 through 126 inclusive:

1. Start from the verified `spleen-8x16.bdf` (SHA-256
   `f74bbf03d508791629f3b0ba37926851a7c5cd78f4fc069e7a270447d82c48dd`).
2. For each `STARTCHAR` block with an `ENCODING` from 32 to 126, read its 16
   `BITMAP` rows in order.
3. Convert each two-digit hexadecimal row to one byte, preserving order.
4. Store the 95 glyph blocks in ascending encoding order in `GLYPHS`
   (`[[u8; 16]; 95]`), with index `encoding - 0x20`.

The conversion uses no rasterizer and no external dependency.
