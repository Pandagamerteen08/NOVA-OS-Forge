//! x86-64 paging integration.
//!
//! The testable model (capabilities, entries, flags, levels, reader and
//! walker) lives in `nova-memory`. This module only performs the privileged
//! work: CPUID collection, control-register reads, HHDM-backed page-table
//! reads and serial reporting.
//!
//! Live page tables stay unchanged during discovery. The store writes only to
//! frames that it allocated itself, so it cannot disturb Limine's tables. No
//! control register is written and no TLB operation is executed yet.

pub mod capabilities;
pub mod clone;
pub mod reader;
pub mod store;
pub mod translate;
