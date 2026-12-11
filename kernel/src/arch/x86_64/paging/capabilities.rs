//! x86-64 paging capability detection and live state reporting.

use core::arch::asm;
use core::arch::x86_64::{__cpuid, __cpuid_count};

use nova_memory::paging::capabilities::{ActivePagingState, CpuidPagingLeaves, PagingCapabilities};

/// A validated snapshot of the paging capabilities and the live state.
///
/// The snapshot lets later boot code reuse the CPUID result and the
/// control-register values without a second privileged read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PagingSnapshot {
    /// CPU-supported paging features.
    pub capabilities: PagingCapabilities,
    /// Live paging control-register state.
    pub state: ActivePagingState,
}

/// Collects the CPUID values that describe paging capabilities.
fn detect_capabilities() -> PagingCapabilities {
    let basic = __cpuid(0);
    let extended = __cpuid(0x8000_0000);

    let leaf1 = if basic.eax >= 1 {
        __cpuid(1)
    } else {
        __cpuid(0)
    };

    let leaf7 = if basic.eax >= 7 {
        __cpuid_count(7, 0)
    } else {
        __cpuid(0)
    };

    let extended1 = if extended.eax >= 0x8000_0001 {
        __cpuid(0x8000_0001)
    } else {
        __cpuid(0)
    };

    let extended8 = if extended.eax >= 0x8000_0008 {
        __cpuid(0x8000_0008)
    } else {
        __cpuid(0)
    };

    PagingCapabilities::decode(CpuidPagingLeaves {
        maximum_basic_leaf: basic.eax,
        maximum_extended_leaf: extended.eax,
        leaf1_ecx: leaf1.ecx,
        leaf7_ecx: leaf7.ecx,
        extended1_edx: extended1.edx,
        extended8_eax: extended8.eax,
    })
}

/// Reads the live paging control registers without changing them.
///
/// # Safety
///
/// This function executes privileged instructions and must only be called
/// from kernel mode on an x86-64 processor.
unsafe fn read_active_state() -> ActivePagingState {
    let cr0: u64;
    let cr3: u64;
    let cr4: u64;
    let efer_low: u32;
    let efer_high: u32;

    unsafe {
        asm!(
            "mov {}, cr0",
            out(reg) cr0,
            options(nomem, nostack, preserves_flags)
        );
        asm!(
            "mov {}, cr3",
            out(reg) cr3,
            options(nomem, nostack, preserves_flags)
        );
        asm!(
            "mov {}, cr4",
            out(reg) cr4,
            options(nomem, nostack, preserves_flags)
        );

        // IA32_EFER is MSR 0xC0000080.
        asm!(
            "rdmsr",
            in("ecx") 0xC000_0080u32,
            out("eax") efer_low,
            out("edx") efer_high,
            options(nomem, nostack, preserves_flags)
        );
    }

    let efer = ((efer_high as u64) << 32) | efer_low as u64;

    ActivePagingState::from_registers(cr0, cr3, cr4, efer)
}

/// Returns a short status word for a capability.
const fn supported(value: bool) -> &'static str {
    if value {
        "supported."
    } else {
        "not supported."
    }
}

/// Reports paging capabilities and the live paging state over COM1.
///
/// The report is read-only. It never changes CR0, CR3, CR4, EFER or any page
/// table, so every bootloader-provided mapping stays exactly as Limine left
/// it. Returns the validated snapshot, or `None` when the active state is
/// inconsistent with the CPU.
pub fn report() -> Option<PagingSnapshot> {
    let capabilities = detect_capabilities();

    unsafe {
        crate::serial::write_line("[MEMORY] Paging capability detection complete.");

        crate::serial::write_string("[MEMORY] Physical address width: ");
        crate::write_number(capabilities.physical_address_bits as u64);
        crate::serial::write_line(" bits");

        crate::serial::write_string("[MEMORY] 2 MiB pages: ");
        crate::serial::write_line(supported(capabilities.page_2m_supported));

        crate::serial::write_string("[MEMORY] 1 GiB pages: ");
        crate::serial::write_line(supported(capabilities.page_1g_supported));

        crate::serial::write_string("[MEMORY] No-execute: ");
        crate::serial::write_line(supported(capabilities.nx_supported));

        crate::serial::write_string("[MEMORY] PCID: ");
        crate::serial::write_line(supported(capabilities.pcid_supported));

        crate::serial::write_string("[MEMORY] Five-level paging: ");
        crate::serial::write_line(supported(capabilities.five_level_supported));
    }

    let state = unsafe { read_active_state() };

    unsafe {
        crate::serial::write_string("[MEMORY] Active paging: ");
        crate::serial::write_line(if state.paging_enabled {
            "enabled."
        } else {
            "disabled."
        });

        crate::serial::write_string("[MEMORY] Active paging levels: ");
        crate::write_number(state.levels().count() as u64);
        crate::serial::write_line("");

        crate::serial::write_string("[MEMORY] CR3: ");
        crate::write_hex_u64(state.cr3);
        crate::serial::write_line("");

        crate::serial::write_string("[MEMORY] PAE: ");
        crate::serial::write_line(if state.physical_address_extension {
            "active."
        } else {
            "inactive."
        });

        crate::serial::write_string("[MEMORY] Long mode: ");
        crate::serial::write_line(if state.long_mode_active {
            "active."
        } else {
            "inactive."
        });

        crate::serial::write_string("[MEMORY] NXE: ");
        crate::serial::write_line(if state.no_execute_enabled {
            "enabled."
        } else {
            "disabled."
        });

        crate::serial::write_string("[MEMORY] PCIDE: ");
        crate::serial::write_line(if state.pcid_enabled {
            "enabled."
        } else {
            "disabled."
        });

        crate::serial::write_string("[MEMORY] LA57: ");
        crate::serial::write_line(if state.five_level_active {
            "active."
        } else {
            "inactive."
        });
    }

    match state.validate(capabilities) {
        Ok(()) => {
            unsafe {
                crate::serial::write_line("[MEMORY] Active paging validation passed.");
            }

            Some(PagingSnapshot {
                capabilities,
                state,
            })
        }

        Err(error) => {
            unsafe {
                crate::serial::write_string("[MEMORY] Active paging validation failed: ");
                crate::serial::write_line(error.description());
            }

            None
        }
    }
}
