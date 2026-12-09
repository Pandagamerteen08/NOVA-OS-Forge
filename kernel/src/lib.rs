#![no_std]

//! NOVA OS kernel library.
//!
//! This crate contains reusable kernel functionality.
//! The executable entry point is maintained separately in main.rs.

/// Kernel name.
pub const KERNEL_NAME: &str = "NOVA OS";

/// Kernel version.
pub const KERNEL_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Kernel architecture.
pub const KERNEL_ARCHITECTURE: &str = "x86_64";

/// Current kernel development stage.
pub const KERNEL_STAGE: &str = "Early Development";
