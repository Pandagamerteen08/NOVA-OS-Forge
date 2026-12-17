//! Kernel-side x87/SSE state setup and `FXSAVE`/`FXRSTOR` wrappers.
//!
//! The kernel uses eager state switching: every user task owns one 16-byte
//! aligned [`FxSaveArea`] and the scheduler saves the old task before restoring
//! the next. This module does not depend on lazy `CR0.TS` switching.
//!
//! Initialization must run once at CPL0 with maskable interrupts disabled,
//! before any kernel or user code executes x87/SSE instructions. It verifies
//! the CR0 and CR4 control bits by readback, including that `CR4.OSXSAVE` is
//! clear. The kernel target does not use SSE registers in Rust code; user code
//! starts from [`FxSaveArea::default_state`]. A future kernel change that uses
//! SSE must save the current user state around that use.
//!
//! All functions in this module are single-processor operations. A future SMP
//! implementation must run the enable sequence on each CPU and provide a
//! per-CPU/GS-based current-state pointer.

use core::arch::asm;
use core::arch::x86_64::__cpuid;

pub use nova_cpu::fpu::FxSaveArea;

/// CPUID leaf 1 EDX bit for `FXSAVE`/`FXRSTOR`.
const CPUID_EDX_FXSR: u32 = 1 << 24;

/// CPUID leaf 1 EDX bit for SSE.
const CPUID_EDX_SSE: u32 = 1 << 25;

/// CPUID leaf 1 EDX bit for SSE2.
const CPUID_EDX_SSE2: u32 = 1 << 26;

/// CR0 bit 1: monitor coprocessor.
const CR0_MP: u64 = 1 << 1;

/// CR0 bit 2: emulation; must be clear to use native x87.
const CR0_EM: u64 = 1 << 2;

/// CR0 bit 3: task switched; cleared because NOVA uses eager switching.
const CR0_TS: u64 = 1 << 3;

/// CR4 bit 9: enable `FXSAVE`/`FXRSTOR` and SSE state support.
const CR4_OSFXSR: u64 = 1 << 9;

/// CR4 bit 10: enable `#XM` for unmasked SIMD floating-point exceptions.
const CR4_OSXMMEXCPT: u64 = 1 << 10;

/// CR4 bit 18: enable XSAVE and extended processor state. NOVA keeps this
/// clear so legacy `FXSAVE`/`FXRSTOR` owns all enabled user SIMD state.
const CR4_OSXSAVE: u64 = 1 << 18;

/// Reads CR0.
///
/// # Safety
///
/// The caller must be at CPL0. Reading CR0 has no side effects.
unsafe fn read_cr0() -> u64 {
    let value: u64;

    // Safety: `mov` from CR0 is valid at CPL0 and does not access memory.
    unsafe {
        asm!("mov {}, cr0", out(reg) value, options(nomem, nostack, preserves_flags));
    }

    value
}

/// Writes CR0.
///
/// # Safety
///
/// The caller must be at CPL0, must keep all required system bits intact, and
/// must not enable/disable paging or protection in a way that breaks the
/// current execution context.
unsafe fn write_cr0(value: u64) {
    // Safety: the caller guarantees the required CPL and control bits.
    unsafe {
        asm!("mov cr0, {}", in(reg) value, options(nomem, nostack, preserves_flags));
    }
}

/// Reads CR4.
///
/// # Safety
///
/// The caller must be at CPL0. Reading CR4 has no side effects.
unsafe fn read_cr4() -> u64 {
    let value: u64;

    // Safety: `mov` from CR4 is valid at CPL0 and does not access memory.
    unsafe {
        asm!("mov {}, cr4", out(reg) value, options(nomem, nostack, preserves_flags));
    }

    value
}

/// Writes CR4.
///
/// # Safety
///
/// The caller must be at CPL0 and must preserve all existing feature-enable
/// bits while setting only the FPU/SSE bits owned by this module.
unsafe fn write_cr4(value: u64) {
    // Safety: the caller guarantees the required CPL and feature-bit policy.
    unsafe {
        asm!("mov cr4, {}", in(reg) value, options(nomem, nostack, preserves_flags));
    }
}

/// Returns true when CPUID reports FXSR, SSE and SSE2.
fn cpu_supports_fxsave() -> Result<(), &'static str> {
    let leaf = __cpuid(1);
    let edx = leaf.edx;

    if edx & CPUID_EDX_FXSR == 0 {
        return Err("the CPU does not report FXSAVE/FXRSTOR");
    }

    if edx & CPUID_EDX_SSE == 0 {
        return Err("the CPU does not report SSE");
    }

    if edx & CPUID_EDX_SSE2 == 0 {
        return Err("the CPU does not report SSE2");
    }

    Ok(())
}

/// Enables native x87 and SSE state and loads the default state on this CPU.
///
/// This checks CPUID for FXSR, SSE and SSE2, clears `CR0.EM` and `CR0.TS`,
/// sets `CR0.MP`, sets `CR4.OSFXSR` and `CR4.OSXMMEXCPT`, and clears
/// `CR4.OSXSAVE` so AVX/AVX-512 extended state cannot be active while the
/// kernel switches only legacy `FXSAVE` state. It reads CR0 and CR4 back and
/// fails closed if any required bit did not take effect. It then loads the
/// default x87/SSE state with `FXRSTOR`.
///
/// # Safety
///
/// - The caller must be at CPL0 with maskable interrupts disabled.
/// - The function must run once per CPU before any x87/SSE instruction.
/// - No live user FPU/SSE state may exist on the current CPU.
/// - The caller must preserve the returned `Result` and stop boot on error.
pub unsafe fn initialize() -> Result<(), &'static str> {
    cpu_supports_fxsave()?;

    let cr0 = unsafe { read_cr0() };
    let new_cr0 = (cr0 & !(CR0_EM | CR0_TS)) | CR0_MP;

    if new_cr0 != cr0 {
        // Safety: CPL0 and interrupts-disabled preconditions are documented
        // on this function; only the x87 control bits are changed.
        unsafe {
            write_cr0(new_cr0);
        }
    }

    let cr4 = unsafe { read_cr4() };
    let new_cr4 = (cr4 & !CR4_OSXSAVE) | CR4_OSFXSR | CR4_OSXMMEXCPT;

    if new_cr4 != cr4 {
        // Safety: CPL0 preconditions are documented on this function; only
        // OSFXSR and OSXMMEXCPT are added and OSXSAVE is cleared.
        unsafe {
            write_cr4(new_cr4);
        }
    }

    // Verify the write took effect before using any state instruction. A
    // partially applied control-register update must fail closed at boot.
    //
    // Safety: the caller guarantees CPL0; reads have no side effects.
    let applied_cr0 = unsafe { read_cr0() };
    if (applied_cr0 & (CR0_EM | CR0_TS)) != 0 || (applied_cr0 & CR0_MP) == 0 {
        return Err("CR0 x87/SSE control bits did not take effect");
    }

    // Safety: the caller guarantees CPL0; reads have no side effects.
    let applied_cr4 = unsafe { read_cr4() };
    let required_cr4 = CR4_OSFXSR | CR4_OSXMMEXCPT;
    if (applied_cr4 & required_cr4) != required_cr4 || (applied_cr4 & CR4_OSXSAVE) != 0 {
        return Err("CR4 x87/SSE control bits did not take effect");
    }

    // Reset every x87/SSE register and load the default controls after
    // enabling the units. This also clears any XMM state left by firmware.
    //
    // Safety: CPL0 with interrupts disabled; CR0.EM is clear and
    // CR4.OSFXSR is set above.
    unsafe {
        reset_current();
        crate::serial::write_line("[FPU] x87/SSE state enabled.");
    }

    Ok(())
}

/// Saves the current x87/SSE state into `area` with `FXSAVE`.
///
/// # Safety
///
/// - The caller must be at CPL0 with maskable interrupts disabled, or must
///   otherwise guarantee that the current thread cannot be preempted while
///   its FPU state is being saved.
/// - `area` must be a live, writable, 16-byte-aligned [`FxSaveArea`]. The type
///   enforces alignment and size for safe references.
/// - [`initialize`] must have succeeded on this CPU.
pub unsafe fn save(area: &mut FxSaveArea) {
    // Safety: the caller guarantees the required CPL, interrupt state and
    // initialized FPU; `FxSaveArea` has the required 512-byte size and
    // 16-byte alignment.
    unsafe {
        asm!(
            "fxsave [{}]",
            in(reg) area.as_mut_bytes().as_mut_ptr(),
            options(nostack, preserves_flags)
        );
    }
}

/// Restores x87/SSE state from `area` with `FXRSTOR`.
///
/// # Safety
///
/// - The caller must be at CPL0 with maskable interrupts disabled, or must
///   otherwise guarantee that the current thread cannot be preempted while
///   its FPU state is being restored.
/// - `area` must contain a valid state saved by `FXSAVE` on this CPU, a state
///   produced by [`FxSaveArea::default_state`], or another architecturally
///   valid state. The caller must not restore a user-controlled area without
///   validating it first. This wrapper independently rejects reserved MXCSR
///   bits and halts in ring 0 instead of executing a faulting `FXRSTOR`.
/// - [`initialize`] must have succeeded on this CPU.
pub unsafe fn restore(area: &FxSaveArea) {
    if let Err(error) = area.validate_mxcsr() {
        // Safety: the caller has interrupts disabled; serial output is
        // best-effort before halting on corrupted task state.
        unsafe {
            crate::serial::write_string("[FPU] Refusing invalid saved state: ");
            crate::serial::write_line(error.description());
        }

        crate::halt();
    }

    // Safety: the caller guarantees the required CPL, interrupt state,
    // initialized FPU and state provenance; the MXCSR value was validated
    // above; `FxSaveArea` has the required size and alignment.
    unsafe {
        asm!(
            "fxrstor [{}]",
            in(reg) area.as_bytes().as_ptr(),
            out("xmm0") _,
            out("xmm1") _,
            out("xmm2") _,
            out("xmm3") _,
            out("xmm4") _,
            out("xmm5") _,
            out("xmm6") _,
            out("xmm7") _,
            out("xmm8") _,
            out("xmm9") _,
            out("xmm10") _,
            out("xmm11") _,
            out("xmm12") _,
            out("xmm13") _,
            out("xmm14") _,
            out("xmm15") _,
            options(nostack, preserves_flags)
        );
    }
}

/// Resets the current CPU x87/SSE state to the default user state.
///
/// # Safety
///
/// The caller must be at CPL0 with maskable interrupts disabled and
/// [`initialize`] must have succeeded. Any live user state on this CPU is
/// discarded.
pub unsafe fn reset_current() {
    // Safety: CPL0, interrupts disabled and CR4.OSFXSR enabled are caller
    // obligations. `FxSaveArea::default_state` is a valid legacy state with
    // zero registers, the default x87 control word and default MXCSR.
    let default_state = FxSaveArea::default_state();
    unsafe {
        restore(&default_state);
    }
}
