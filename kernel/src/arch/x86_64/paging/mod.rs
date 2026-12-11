//! x86-64 paging integration.
//!
//! The testable model (capabilities, entries, flags and levels) lives in
//! `nova-memory`. This module only performs the privileged work: CPUID
//! collection, control-register reads and serial reporting.

pub mod capabilities;
