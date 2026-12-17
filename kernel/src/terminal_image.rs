#![cfg_attr(
    any(
        feature = "exception-test",
        feature = "page-fault-test",
        feature = "block-test"
    ),
    allow(dead_code)
)]

//! Embedded native Terminal and security-probe user-space ELFs.
//!
//! `kernel/build.rs` builds `applications/terminal` and `tests/probes/terminal-security`
//! for `x86_64-unknown-none` and places the static ELFs in `OUT_DIR`. The kernel
//! loads these bytes through the normal ring-3 ELF loader; no filesystem is
//! involved.

/// Static ring-3 Terminal image embedded in the kernel.
pub static TERMINAL_ELF: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/terminal.elf"));

/// Terminal variant that owns the services and exits intentionally.
pub static TERMINAL_EXIT_TEST_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/terminal_exit_test.elf"));

/// Terminal variant that owns the services and faults intentionally.
pub static TERMINAL_FAULT_TEST_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/terminal_fault_test.elf"));

/// Unauthorized ring-3 syscall security probe.
pub static SECURITY_PROBE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/security_probe.elf"));

/// Ordinary survivor process run after intentional Terminal failure tests.
pub static SURVIVOR_PROBE_ELF: &[u8] =
    include_bytes!(concat!(env!("OUT_DIR"), "/survivor_probe.elf"));
