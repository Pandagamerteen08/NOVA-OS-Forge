//! Native x86-64 processor infrastructure.

pub mod acpi;
pub mod apic;
pub mod context;
pub mod cpuid;
pub mod ecam;
pub mod fpu;
pub mod gdt;
pub mod idt;
pub mod interrupts;
pub mod loader;
pub mod paging;
pub mod pat;
pub mod pci;
pub mod process;
pub mod syscall;
pub mod tss;
pub mod user;
pub mod validation;
