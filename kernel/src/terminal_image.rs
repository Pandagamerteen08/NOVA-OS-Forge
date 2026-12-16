#![cfg_attr(
    any(
        feature = "exception-test",
        feature = "page-fault-test",
        feature = "block-test"
    ),
    allow(dead_code)
)]

//! Embedded native Terminal user-space ELF.
//!
//! `kernel/build.rs` builds `userland/terminal` for `x86_64-unknown-none` and
//! places the static ELF in `OUT_DIR/terminal.elf`. The kernel loads these
//! bytes through the normal ring-3 ELF loader; no filesystem is involved.

/// Static ring-3 Terminal image embedded in the kernel.
pub static TERMINAL_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/terminal.elf"));
