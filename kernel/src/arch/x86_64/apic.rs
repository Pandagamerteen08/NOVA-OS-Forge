//! Local APIC and I/O APIC register access.
//!
//! K4.3 maps the controller windows as uncacheable memory and reads the local
//! APIC ID, version, spurious-vector and task-priority registers. It also reads
//! the identification and version registers of every I/O APIC.
//!
//! Reading an I/O APIC register requires a selector write. No other controller
//! register is written. Interrupts remain disabled, no redirection entry is
//! programmed, and no interrupt is enabled.

use core::arch::asm;
use core::arch::x86_64::__cpuid;
use core::sync::atomic::{Ordering, compiler_fence};

use nova_acpi::madt::Madt;
use nova_apic::{
    IA32_APIC_BASE_MSR, MAX_IO_APIC_WINDOWS, MMIO_WINDOW_BYTES, decode_apic_base, decode_io_id,
    decode_io_version, decode_local_id, decode_local_version, decode_spurious_vector,
    decode_task_priority, io, local, local_window, validate_mmio_window, xapic_mode_base,
};

use super::paging::capabilities::PagingSnapshot;

/// Reads and reports the APIC registers.
///
/// Returns true when the CPUID, base MSR, topology IDs and every register read
/// validate. The controller windows must already be mapped as uncacheable.
pub fn report(paging: PagingSnapshot, topology: Option<&Madt>) -> bool {
    unsafe {
        crate::serial::write_line("[APIC] Register access started.");
    }

    match read_topology(paging, topology) {
        Ok(()) => {
            unsafe {
                crate::serial::write_line("[APIC] Register access complete.");
                crate::serial::write_line("[APIC] Interrupts remain disabled.");
            }

            true
        }

        Err(reason) => fail(reason),
    }
}

/// Runs the validation and register-read sequence.
fn read_topology(paging: PagingSnapshot, topology: Option<&Madt>) -> Result<(), &'static str> {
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

    if topology.io_apics().len() > MAX_IO_APIC_WINDOWS {
        return Err("the MADT reports more I/O APICs than the APIC window can hold");
    }

    validate_mmio_window(
        summary.local_apic_address,
        paging.capabilities.physical_address_bits,
    )
    .map_err(|error| error.description())?;

    let mut msr = read_apic_base_msr();

    // Firmware may leave x2APIC enabled. Limine tries to disable it when the
    // kernel does not request the MP feature, but does not fail if firmware
    // refuses. Clear the x2APIC enable bit so the local APIC uses its MMIO
    // window, then verify the mode switch took effect.
    if msr & (1 << 10) != 0 {
        unsafe {
            crate::serial::write_line(
                "[APIC] Firmware left x2APIC enabled; switching to xAPIC MMIO mode.",
            );
        }

        // Safety: CPL0 early boot; clearing bit 10 preserves the APIC base
        // address, enable bit and reserved bits.
        unsafe {
            write_apic_base_msr(xapic_mode_base(msr));
        }
        msr = read_apic_base_msr();

        if msr & (1 << 10) != 0 {
            return Err("the local APIC x2APIC mode could not be disabled");
        }
    }

    let base = decode_apic_base(msr).map_err(|error| error.description())?;

    if base.address != summary.local_apic_address {
        return Err("IA32_APIC_BASE does not match the MADT local APIC address");
    }

    if base.x2apic {
        return Err("the local APIC is still in x2APIC mode");
    }

    if !base.enabled {
        return Err("the local APIC is disabled in IA32_APIC_BASE");
    }

    unsafe {
        crate::serial::write_string("[APIC] IA32_APIC_BASE: ");
        crate::write_hex_u64(msr);
        crate::serial::write_string(", BSP=");
        crate::serial::write_string(if base.bootstrap { "yes" } else { "no" });
        crate::serial::write_string(", enabled=");
        crate::serial::write_string(if base.enabled { "yes" } else { "no" });
        crate::serial::write_line("");

        crate::serial::write_string("[APIC] Local APIC physical window: ");
        crate::write_hex_u64(base.address);
        crate::serial::write_string(", ");
        crate::write_number(MMIO_WINDOW_BYTES);
        crate::serial::write_line(" bytes.");

        crate::serial::write_string("[APIC] Local APIC virtual window: ");
        crate::write_hex_u64(local_window());
        crate::serial::write_line("");
    }

    let id_value = read_mmio(local_window(), local::ID);
    let version_value = read_mmio(local_window(), local::VERSION);
    let spurious_value = read_mmio(local_window(), local::SPURIOUS_VECTOR);
    let priority_value = read_mmio(local_window(), local::TASK_PRIORITY);

    let id = decode_local_id(id_value);
    let version = decode_local_version(version_value);
    let spurious = decode_spurious_vector(spurious_value);
    let priority = decode_task_priority(priority_value);

    let known_id = topology
        .local_apics()
        .iter()
        .any(|entry| entry.enabled && entry.apic_id == u32::from(id));

    if !known_id {
        return Err("the local APIC ID does not match an enabled MADT processor");
    }

    unsafe {
        crate::serial::write_string("[APIC] Local APIC ID: ");
        crate::write_number(id as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[APIC] Local APIC version: ");
        crate::write_hex_u64(version.version as u64);

        crate::serial::write_string(", max LVT entries: ");
        crate::write_number(version.max_lvt_entries as u64);

        crate::serial::write_string(", EOI suppression: ");
        crate::serial::write_line(if version.eoi_suppression {
            "yes."
        } else {
            "no."
        });

        crate::serial::write_string("[APIC] Spurious vector: ");
        crate::write_hex_u64(spurious.vector as u64);

        crate::serial::write_string(", software enabled: ");
        crate::serial::write_line(if spurious.enabled { "yes." } else { "no." });

        crate::serial::write_string("[APIC] Task priority class: ");
        crate::write_number(priority.priority_class as u64);

        crate::serial::write_string(", subclass: ");
        crate::write_number(priority.subclass as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[APIC] MADT local APIC entries: ");
        crate::write_number(summary.local_apic_count as u64);
        crate::serial::write_line("");
    }

    for (index, io_apic) in topology.io_apics().iter().enumerate() {
        let virtual_address =
            nova_apic::io_window(index).ok_or("an I/O APIC index is outside the APIC window")?;

        validate_mmio_window(
            io_apic.address as u64,
            paging.capabilities.physical_address_bits,
        )
        .map_err(|error| error.description())?;

        let id_value = read_io_register(virtual_address, io::ID_REGISTER);
        let version_value = read_io_register(virtual_address, io::VERSION_REGISTER);

        let id = decode_io_id(id_value);
        let version = decode_io_version(version_value);

        if id != io_apic.id {
            return Err("an I/O APIC ID does not match the MADT entry");
        }

        unsafe {
            crate::serial::write_string("[APIC] I/O APIC ");
            crate::write_number(index as u64);

            crate::serial::write_string(" physical: ");
            crate::write_hex_u64(io_apic.address as u64);

            crate::serial::write_string(", virtual: ");
            crate::write_hex_u64(virtual_address);

            crate::serial::write_string(", ID: ");
            crate::write_number(id as u64);

            crate::serial::write_string(", version: ");
            crate::write_hex_u64(version.version as u64);

            crate::serial::write_string(", redirection entries: ");
            crate::write_number(version.redirection_entries() as u64);

            crate::serial::write_string(", GSI base: ");
            crate::write_number(io_apic.gsi_base as u64);
            crate::serial::write_line("");
        }
    }

    unsafe {
        crate::serial::write_string("[APIC] I/O APIC registers read: ");
        crate::write_number(summary.io_apic_count as u64);
        crate::serial::write_line("");
    }

    Ok(())
}

/// Reads one 32-bit local APIC register.
fn read_mmio(base: u64, offset: u32) -> u32 {
    // Safety: the local APIC window is mapped as uncacheable and the offset is
    // inside the 4 KiB window. The read has no side effect.
    unsafe { core::ptr::read_volatile((base + offset as u64) as *const u32) }
}

/// Reads one I/O APIC register.
///
/// The selector write is required by the hardware. It changes no redirection,
/// mask or other configuration state.
fn read_io_register(base: u64, index: u8) -> u32 {
    let selector = (base + io::REGISTER_SELECT as u64) as *mut u32;
    let window = (base + io::DATA_WINDOW as u64) as *const u32;

    // Safety: the I/O APIC window is mapped as uncacheable. The selector
    // register accepts the read index and the data window returns the value.
    unsafe {
        core::ptr::write_volatile(selector, index as u32);
        compiler_fence(Ordering::SeqCst);
        core::ptr::read_volatile(window)
    }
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

/// Writes `IA32_APIC_BASE`.
///
/// # Safety
///
/// The caller must be in kernel mode on an x86-64 processor and must pass a
/// value that preserves the APIC base address and reserved bits.
unsafe fn write_apic_base_msr(value: u64) {
    let low = value as u32;
    let high = (value >> 32) as u32;

    // Safety: kernel mode is required for `wrmsr`; the caller guarantees the
    // value keeps the base address and reserved bits valid.
    unsafe {
        asm!(
            "wrmsr",
            in("ecx") IA32_APIC_BASE_MSR,
            in("eax") low,
            in("edx") high,
            options(nomem, nostack, preserves_flags)
        );
    }
}

/// Reports a validation or read failure and returns false.
fn fail(reason: &str) -> bool {
    unsafe {
        crate::serial::write_string("[APIC] Register access failed: ");
        crate::serial::write_line(reason);
    }

    false
}
