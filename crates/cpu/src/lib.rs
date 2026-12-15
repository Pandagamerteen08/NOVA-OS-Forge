#![no_std]

//! Host-testable decoders for x86-64 CPU identification and descriptor tables.
//!
//! This crate holds the pure logic that the kernel relies on: CPU vendor and
//! feature decoding, GDT and IDT descriptor encoding, and stack range checks.
//! It executes no privileged instruction, so every function can be unit-tested
//! on a normal development host.

pub mod cpuid;
pub mod descriptor;
pub mod fpu;
pub mod page_fault;
pub mod pat;
pub mod stack;
