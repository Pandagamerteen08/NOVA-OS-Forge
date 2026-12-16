//! Architecture-independent x86-64 paging model.
//!
//! This module contains the pure decoding and validation logic for page-table
//! entries, page flags and paging capabilities, and a reader abstraction that
//! a synthetic test or a future kernel reader can implement. It never touches
//! control registers or page tables, so every rule can be tested on the host.
//!
//! The kernel performs the privileged work: CPUID collection and reading the
//! live control registers. It passes the values to the constructors here.

pub mod capabilities;
pub mod entry;
pub mod flags;
pub mod layout;
pub mod levels;
pub mod ownership;
pub mod reader;
pub mod supervisor;
pub mod table;
pub mod tlb;
pub mod walker;
