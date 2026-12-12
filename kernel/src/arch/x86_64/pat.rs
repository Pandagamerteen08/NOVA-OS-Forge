//! Program the page-attribute table for uncacheable device mappings.
//!
//! NOVA defines PAT entry 4 as uncacheable. The page-table mapping selects that
//! entry with the PAT bit and leaves PWT and PCD clear. The kernel still has no
//! mapping that uses PAT before this function runs, so the update cannot change
//! an existing translation. A `wbinvd` makes the new attribute visible before
//! the first device access.
//!
//! This module writes one MSR. It does not map a page or touch a device.

use core::arch::asm;
use core::arch::x86_64::__cpuid;

use nova_cpu::pat::{IA32_PAT_MSR, MMIO_PAT_INDEX, MemoryType, get_entry, set_entry};

/// Programs PAT entry 4 as uncacheable.
///
/// Returns an error when the CPU reports no PAT, when the current entry cannot
/// be decoded, or when the updated entry cannot be read back.
pub fn initialize() -> Result<(), &'static str> {
    let leaf = __cpuid(1);

    if leaf.edx & (1 << 16) == 0 {
        return Err("the CPU reports no page-attribute table");
    }

    // Safety: kernel mode is required for `rdmsr`. This reads one MSR and
    // changes no memory.
    let old = unsafe { read_msr(IA32_PAT_MSR) };

    let old_entry = get_entry(old, MMIO_PAT_INDEX).map_err(|error| error.description())?;

    let updated = set_entry(old, MMIO_PAT_INDEX, MemoryType::Uncacheable)
        .map_err(|error| error.description())?;

    let changed = updated != old;

    if !changed {
        unsafe {
            crate::serial::write_line("[PAT] Entry 4 is already uncacheable.");
        }
    } else {
        // Safety: kernel mode is required for `wrmsr`. The value keeps every
        // other PAT entry and replaces only the 8-bit entry 4.
        unsafe {
            write_msr(IA32_PAT_MSR, updated);
        }

        // Safety: `wbinvd` is privileged, has no stack operands and affects
        // only processor caches. It is required before device memory is used.
        unsafe {
            asm!("wbinvd", options(nostack, preserves_flags));
        }
    }

    let read_back = unsafe { read_msr(IA32_PAT_MSR) };

    if get_entry(read_back, MMIO_PAT_INDEX) != Ok(MemoryType::Uncacheable) {
        return Err("PAT entry 4 did not stay uncacheable");
    }

    unsafe {
        crate::serial::write_string("[PAT] IA32_PAT before: ");
        crate::write_hex_u64(old);
        crate::serial::write_line("");

        crate::serial::write_string("[PAT] IA32_PAT after:  ");
        crate::write_hex_u64(read_back);
        crate::serial::write_line("");

        crate::serial::write_string("[PAT] Entry ");
        crate::write_number(MMIO_PAT_INDEX as u64);

        if changed {
            crate::serial::write_string(" changed from ");
        } else {
            crate::serial::write_string(" remains ");
        }

        crate::serial::write_line(memory_type_name(old_entry));

        crate::serial::write_line("[PAT] Uncacheable device mapping support ready.");
    }

    Ok(())
}

/// Returns a short name for one memory type.
const fn memory_type_name(memory_type: MemoryType) -> &'static str {
    match memory_type {
        MemoryType::Uncacheable => "uncacheable (UC)",
        MemoryType::WriteCombining => "write-combining (WC)",
        MemoryType::WriteThrough => "write-through (WT)",
        MemoryType::WriteProtected => "write-protected (WP)",
        MemoryType::WriteBack => "write-back (WB)",
        MemoryType::UncacheableMinus => "uncacheable minus (UC-)",
    }
}

/// Reads one MSR.
///
/// # Safety
///
/// The caller must be in ring 0 on an x86-64 processor that supports `rdmsr`.
unsafe fn read_msr(msr: u32) -> u64 {
    let low: u32;
    let high: u32;

    // Safety: the caller guarantees ring 0.
    unsafe {
        asm!(
            "rdmsr",
            in("ecx") msr,
            out("eax") low,
            out("edx") high,
            options(nomem, nostack, preserves_flags)
        );
    }

    ((high as u64) << 32) | low as u64
}

/// Writes one MSR.
///
/// # Safety
///
/// The caller must be in ring 0 on an x86-64 processor and must pass a value
/// that is valid for the selected MSR.
unsafe fn write_msr(msr: u32, value: u64) {
    // Safety: the caller guarantees ring 0 and a valid value.
    unsafe {
        asm!(
            "wrmsr",
            in("ecx") msr,
            in("eax") value as u32,
            in("edx") (value >> 32) as u32,
            options(nomem, nostack, preserves_flags)
        );
    }
}
