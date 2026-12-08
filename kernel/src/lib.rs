#![no_std]

// NOVA OS kernel library scaffold.
// This is not yet a bootable kernel entry point.

pub const KERNEL_NAME: &str = "NOVA OS";
pub const KERNEL_VERSION: &str = env!("CARGO_PKG_VERSION");
