//! Local APIC and I/O APIC groundwork.
//!
//! K4.2 validates the APIC windows that the MADT reports and decodes
//! `IA32_APIC_BASE`. It does not map or touch controller registers: NOVA has
//! no PAT/UC memory attribute support yet, and normal cacheable mappings are
//! not valid for device MMIO.
//!
//! Nothing here writes a register, routes an interrupt or enables `IF`.

use core::arch::asm;
use core::arch::x86_64::__cpuid;

use nova_acpi::madt::Madt;
use nova_apic::{IA32_APIC_BASE_MSR, MMIO_WINDOW_BYTES, decode_apic_base, validate_mmio_window};

use super::paging::capabilities::PagingSnapshot;

/// Validates and reports the APIC groundwork.
///
/// Returns true when the CPUID, base MSR and every MADT window validate.
pub fn report(paging: PagingSnapshot, topology: Option<Madt>) -> bool {
    unsafe {
        crate::serial::write_line("[APIC] Groundwork started.");
    }

    match validate(paging, topology) {
        Ok(()) => {
            unsafe {
                crate::serial::write_line("[APIC] APIC groundwork validated.");
                crate::serial::write_line(
                    "[APIC] Register access deferred: PAT/UC mapping is not implemented.",
                );
                crate::serial::write_line("[APIC] Interrupts remain disabled.");
            }

            true
        }

        Err(reason) => fail(reason),
    }
}

/// Runs the validation sequence.
fn validate(paging: PagingSnapshot, topology: Option<Madt>) -> Result<(), &'static str> {
    let leaf = __cpuid(1);
    let apic_supported = leaf.edx & (1 << 9) != 0;
    let x2apic_supported = leaf.ecx & (1 << 21) != 0;

    unsafe {
        crate::serial::write_string("[APIC] CPUID APIC support: ");
        crate::serial::write_line(if apic_supported { "yes." } else { "no." });

        crate::serial::write_string("[APIC] CPUID x2APIC support: ");
        crate::serial::write_line(if x2apic_supported { "yes." } else { "no." });
    }

    if !apic_supported {
        return Err("the CPU reports no local APIC");
    }

    let topology = topology.ok_or("the ACPI MADT topology is unavailable")?;
    let summary = topology.summary();

    validate_mmio_window(
        summary.local_apic_address,
        paging.capabilities.physical_address_bits,
    )
    .map_err(|error| error.description())?;

    let msr = read_apic_base_msr();
    let base = decode_apic_base(msr).map_err(|error| error.description())?;

    if base.address != summary.local_apic_address {
        return Err("IA32_APIC_BASE does not match the MADT local APIC address");
    }

    unsafe {
        crate::serial::write_string("[APIC] IA32_APIC_BASE: ");
        crate::write_hex_u64(msr);
        crate::serial::write_string(", BSP=");
        crate::serial::write_string(if base.bootstrap { "yes" } else { "no" });
        crate::serial::write_string(", enabled=");
        crate::serial::write_string(if base.enabled { "yes" } else { "no" });
        crate::serial::write_string(", x2APIC=");
        crate::serial::write_string(if base.x2apic { "yes" } else { "no" });
        crate::serial::write_line(".");

        crate::serial::write_string("[APIC] Local APIC window validated: ");
        crate::write_hex_u64(base.address);
        crate::serial::write_string(", ");
        crate::write_number(MMIO_WINDOW_BYTES);
        crate::serial::write_line(" bytes.");

        crate::serial::write_string("[APIC] Local APIC entries: ");
        crate::write_number(summary.local_apic_count as u64);
        crate::serial::write_line(".");
    }

    for io_apic in topology.io_apics() {
        validate_mmio_window(
            io_apic.address as u64,
            paging.capabilities.physical_address_bits,
        )
        .map_err(|error| error.description())?;

        unsafe {
            crate::serial::write_string("[APIC] I/O APIC window: ");
            crate::write_hex_u64(io_apic.address as u64);
            crate::serial::write_string(", GSI base ");
            crate::write_number(io_apic.gsi_base as u64);
            crate::serial::write_line(".");
        }
    }

    unsafe {
        crate::serial::write_string("[APIC] I/O APIC windows validated: ");
        crate::write_number(summary.io_apic_count as u64);
        crate::serial::write_line(".");
    }

    Ok(())
}

/// Reads `IA32_APIC_BASE`.
///
/// # Safety
///
/// The caller must be in kernel mode on an x86-64 processor. The function
/// reads one MSR and changes nothing.
fn read_apic_base_msr() -> u64 {
    let low: u32;
    let high: u32;

    // Safety: kernel mode is required for `rdmsr`. The instruction reads one
    // model-specific register and has no memory side effects.
    unsafe {
        asm!(
            "rdmsr",
            in("ecx") IA32_APIC_BASE_MSR,
            out("eax") low,
            out("edx") high,
            options(nomem, nostack, preserves_flags)
        );
    }

    ((high as u64) << 32) | low as u64
}

/// Reports a validation failure and returns false.
fn fail(reason: &str) -> bool {
    unsafe {
        crate::serial::write_string("[APIC] Groundwork failed: ");
        crate::serial::write_line(reason);
    }

    false
}
