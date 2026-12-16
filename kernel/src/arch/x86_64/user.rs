//! Ring-3 test program and the first entry into user mode.
//!
//! The page-table setup maps one code page and one stack page as user
//! accessible. This module copies a small position-independent program into
//! the code page and enters it with `iretq`.
//!
//! The program calls `SYS_PING`, checks the marker, calls `SYS_ADD` and checks
//! the sum, then calls `SYS_EXIT` with code 7. A failed check exits with
//! `0xff`. The kernel intercepts exit and resumes its own context.

use core::arch::asm;
use core::ptr;

use super::fpu;
use super::gdt::{USER_CODE_SELECTOR, USER_DATA_SELECTOR};
use super::paging::layout::{USER_CODE_BASE, USER_STACK_TOP};

/// Bytes available in the user code page.
const USER_PAGE_BYTES: usize = 4096;

/// Extended feature enable register.
const IA32_EFER: u32 = 0xc000_0080;

/// FS segment base address.
const IA32_FS_BASE: u32 = 0xc000_0100;

/// GS segment base address.
const IA32_GS_BASE: u32 = 0xc000_0101;

/// Kernel-mode GS base address.
const IA32_KERNEL_GS_BASE: u32 = 0xc000_0102;

/// `IA32_EFER.SCE`: enables the `SYSCALL`/`SYSRET` instructions.
///
/// NOVA enters the kernel through `int 0x80`, so user code must not be able to
/// invoke a firmware-configured `SYSCALL` entry point.
const EFER_SCE: u64 = 1;

/// CR4.FSGSBASE: lets ring-3 code change FS/GS bases.
const CR4_FSGSBASE: u64 = 1 << 16;

/// CR4.PCIDE: enables process-context identifiers and changes TLB-flush
/// semantics that the current single-root switch path does not use.
const CR4_PCIDE: u64 = 1 << 17;

/// CR4.PKE: enables protection keys for user pages.
const CR4_PKE: u64 = 1 << 22;

/// CR4.PKS: enables protection keys for supervisor pages.
const CR4_PKS: u64 = 1 << 24;

/// CR4 bits for user/supervisor features that NOVA does not save, restore or
/// otherwise own per task. They must be clear before ring 3 runs.
const CR4_UNOWNED_USER_STATE: u64 = CR4_FSGSBASE | CR4_PCIDE | CR4_PKE | CR4_PKS;

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_user_program_start
    .global nova_user_program_end

    nova_user_program_start:
        mov eax, 0
        int 0x80
        cmp eax, 0x41564f4e
        jne 1f

        mov eax, 1
        mov edi, 20
        mov esi, 22
        int 0x80
        cmp eax, 42
        jne 1f

        mov eax, 3
        mov edi, 7
        int 0x80
        ud2

    1:
        mov eax, 3
        mov edi, 0xff
        int 0x80
        ud2

    nova_user_program_end:
"#
);

unsafe extern "C" {
    static nova_user_program_start: u8;
    static nova_user_program_end: u8;
}

/// Returns the user program address and length.
pub fn program_range() -> Result<(*const u8, usize), &'static str> {
    let start = ptr::addr_of!(nova_user_program_start) as usize;
    let end = ptr::addr_of!(nova_user_program_end) as usize;
    let length = end
        .checked_sub(start)
        .filter(|length| *length > 0 && *length <= USER_PAGE_BYTES)
        .ok_or("the user program size is invalid")?;

    Ok((start as *const u8, length))
}

/// Copies the user program into one writable page.
pub fn copy_program_to(destination: u64) -> Result<(), &'static str> {
    let (start, length) = program_range()?;

    // Safety: the destination page is mapped writable and the source is the
    // linker-placed program inside the kernel image.
    unsafe {
        ptr::copy_nonoverlapping(start, destination as *mut u8, length);
    }

    Ok(())
}

/// Copies the user program into the mapped code page.
pub fn copy_program() -> Result<(), &'static str> {
    copy_program_to(USER_CODE_BASE)
}

/// Verifies the hard-coded ring-3 selectors used by the entry trampoline.
const _: () = {
    assert!((USER_CODE_SELECTOR | 3) == 0x3b);
    assert!((USER_DATA_SELECTOR | 3) == 0x43);
};

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_enter_user
    nova_enter_user:
        // Arguments: rdi = entry, rsi = stack top, rdx = RFLAGS.
        // CS = USER_CODE_SELECTOR | 3 (0x3b), SS = USER_DATA_SELECTOR | 3 (0x43).
        push 0x43
        push rsi
        push rdx
        push 0x3b
        push rdi

        // Load the ring-3 data selector into DS and ES so user code cannot
        // inherit kernel data selectors. A selector loaded at CPL0 may carry
        // RPL 3, and the descriptor's DPL 3 permits the load. FS and GS are
        // cleared; their bases were zeroed by Rust before this trampoline.
        xor eax, eax
        mov ax, 0x43
        mov ds, ax
        mov es, ax
        xor eax, eax
        mov fs, ax
        mov gs, ax

        // Clear every general-purpose register after the frame is complete,
        // so ring 3 cannot read kernel GPR state. The caller loads a fresh
        // default x87/SSE FxSaveArea before entering ring 3.
        xor ebx, ebx
        xor ecx, ecx
        xor edx, edx
        xor esi, esi
        xor edi, edi
        xor ebp, ebp
        xor r8d, r8d
        xor r9d, r9d
        xor r10d, r10d
        xor r11d, r11d
        xor r12d, r12d
        xor r13d, r13d
        xor r14d, r14d
        xor r15d, r15d
        iretq
"#
);

unsafe extern "C" {
    fn nova_enter_user(entry: u64, stack_top: u64, flags: u64) -> !;
}

/// Reads one MSR.
///
/// # Safety
///
/// The caller must be at CPL0 on an x86-64 CPU.
unsafe fn read_msr(msr: u32) -> u64 {
    let low: u32;
    let high: u32;

    // Safety: CPL0 is a caller obligation for `rdmsr`.
    unsafe {
        asm!(
            "rdmsr",
            in("ecx") msr,
            out("eax") low,
            out("edx") high,
            options(nomem, nostack, preserves_flags)
        );
    }

    (u64::from(high) << 32) | u64::from(low)
}

/// Writes one MSR.
///
/// # Safety
///
/// The caller must be at CPL0 on an x86-64 CPU and pass a value that is valid
/// for the selected MSR.
unsafe fn write_msr(msr: u32, value: u64) {
    // Safety: CPL0 and value validity are caller obligations for `wrmsr`.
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

/// Reads CR4.
///
/// # Safety
///
/// The caller must be at CPL0. Reading CR4 has no side effects.
unsafe fn read_cr4() -> u64 {
    let value: u64;

    // Safety: reading CR4 is valid at CPL0.
    unsafe {
        asm!(
            "mov {}, cr4",
            out(reg) value,
            options(nomem, nostack, preserves_flags)
        );
    }

    value
}

/// Writes CR4.
///
/// # Safety
///
/// The caller must be at CPL0 and must preserve every control bit that the
/// kernel still relies on.
unsafe fn write_cr4(value: u64) {
    // Safety: CPL0 and control-bit policy are caller obligations.
    unsafe {
        asm!(
            "mov cr4, {}",
            in(reg) value,
            options(nomem, nostack, preserves_flags)
        );
    }
}

/// Clears inherited CPU state that ring 3 must not observe or control.
///
/// Firmware or a bootloader can leave nonzero FS/GS bases, enable `SYSCALL`,
/// or enable user-mode feature bits that NOVA does not save and restore per
/// task. This function clears those states and verifies the result by
/// readback before any ring-3 instruction executes. `CR4.OSXSAVE` and the
/// x87/SSE enable policy remain owned by [`fpu::initialize`].
///
/// # Safety
///
/// The caller must be at CPL0 with maskable interrupts disabled, on an x86-64
/// CPU in long mode. The caller must preserve the returned `Result` and refuse
/// to enter ring 3 or resume a user task on error.
pub unsafe fn clear_user_entry_state() -> Result<(), &'static str> {
    let cr4 = unsafe { read_cr4() };
    let cleared_cr4 = cr4 & !CR4_UNOWNED_USER_STATE;

    if cleared_cr4 != cr4 {
        // Safety: CPL0 is guaranteed by the caller; only unowned user-state
        // feature bits are cleared, leaving all kernel-owned bits unchanged.
        unsafe {
            write_cr4(cleared_cr4);
        }
    }

    // Safety: CPL0 is guaranteed by the caller; reading CR4 has no side effect.
    if unsafe { read_cr4() } & CR4_UNOWNED_USER_STATE != 0 {
        return Err("unowned CR4 user-state bits did not clear");
    }

    let efer = unsafe { read_msr(IA32_EFER) };
    let cleared_efer = efer & !EFER_SCE;

    if cleared_efer != efer {
        // Safety: CPL0 is guaranteed; only SYSCALL/SYSRET enable is cleared
        // and the remaining EFER bits (LME, LMA, NXE, etc.) are preserved.
        unsafe {
            write_msr(IA32_EFER, cleared_efer);
        }
    }

    // Safety: CPL0 is guaranteed; reading an MSR has no memory side effect.
    if unsafe { read_msr(IA32_EFER) } & EFER_SCE != 0 {
        return Err("IA32_EFER.SCE did not clear");
    }

    for (msr, name) in [
        (IA32_FS_BASE, "IA32_FS_BASE"),
        (IA32_GS_BASE, "IA32_GS_BASE"),
        (IA32_KERNEL_GS_BASE, "IA32_KERNEL_GS_BASE"),
    ] {
        if unsafe { read_msr(msr) } != 0 {
            // Safety: CPL0 is guaranteed; zero is a valid base for these MSRs.
            unsafe {
                write_msr(msr, 0);
            }
        }

        // Safety: CPL0 is guaranteed; reading an MSR has no side effect.
        if unsafe { read_msr(msr) } != 0 {
            return Err(match name {
                "IA32_FS_BASE" => "IA32_FS_BASE did not clear",
                "IA32_GS_BASE" => "IA32_GS_BASE did not clear",
                _ => "IA32_KERNEL_GS_BASE did not clear",
            });
        }
    }

    Ok(())
}

/// Enters ring 3 at one entry point with one stack top.
///
/// The function does not return. The user program ends with `SYS_EXIT` or a
/// controlled user fault, which resumes a saved kernel context.
///
/// # Safety
///
/// The entry and stack must be mapped with user permissions, the user segments
/// must exist in the active GDT, and the TSS must hold a valid ring-0 stack.
pub unsafe fn enter_user_at(entry: u64, stack_top: u64) -> ! {
    // Safety: the caller checked the mappings and FPU initialization ran with
    // interrupts disabled. Clear inherited user-visible CPU state and load a
    // fresh default x87/SSE state so ring-3 entry never inherits kernel or
    // firmware state.
    unsafe {
        if let Err(reason) = clear_user_entry_state() {
            crate::serial::write_string("[USER] Refusing ring-3 entry: ");
            crate::serial::write_line(reason);
            crate::halt();
        }

        fpu::reset_current();
        nova_enter_user(entry, stack_top, 0x2)
    }
}

/// Enters ring 3 at the K4.10 fixed program and stack.
///
/// # Safety
///
/// The fixed user pages must be mapped with user permissions.
pub unsafe fn enter_user() -> ! {
    unsafe { enter_user_at(USER_CODE_BASE, USER_STACK_TOP) }
}
