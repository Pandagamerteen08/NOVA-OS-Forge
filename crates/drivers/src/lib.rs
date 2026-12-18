#![no_std]

//! Vendor-neutral driver support.
//!
//! The PCI module owns discovery, BAR decoding and resource claims. Hardware
//! access is supplied by the kernel.

#[cfg(test)]
extern crate std;

pub mod ata;
pub mod dma;
pub mod dma_access;
pub mod framework;
pub mod hda;
pub mod net;
pub mod pci;
pub mod xhci;

/// Module name used by the workspace scaffold checks.
pub const MODULE_NAME: &str = "drivers";
