//! x86-64 paging integration.
//!
//! The testable model (capabilities, entries, flags, levels, reader and
//! walker) lives in `nova-memory`. This module only performs the privileged
//! work: CPUID collection, control-register reads, HHDM-backed page-table
//! reads and serial reporting.
//!
//! Live page tables stay unchanged during discovery. The store writes only to
//! frames that it allocated itself, so it cannot disturb Limine's tables.
//! K3.3-D is the first and only module that writes CR3: it checks every live
//! address against the cloned tree, switches, verifies, and restores Limine's
//! tree on failure. No TLB operation is executed yet.

pub mod apic_mmio;
pub mod capabilities;
pub mod clone;
pub mod layout;
pub mod reader;
pub mod store;
pub mod switch;
pub mod tlb;
pub mod translate;
