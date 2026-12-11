//! x86-64 paging integration.
//!
//! The testable model (capabilities, entries, flags, levels, reader and
//! walker) lives in `nova-memory`. This module only performs the privileged
//! work: CPUID collection, control-register reads, HHDM-backed page-table
//! reads and serial reporting.
//!
//! Every operation here is read-only. No control register is written, no
//! page-table entry is changed and no TLB operation is executed.

pub mod capabilities;
pub mod reader;
pub mod translate;
