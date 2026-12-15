//! Ring-3 test program and the first entry into user mode.
//!
//! The page-table setup maps one code page and one stack page as user
//! accessible. This module copies a small position-independent program into
//! the code page and enters it with `iretq`.
//!
//! The program calls `SYS_PING`, checks the marker, calls `SYS_ADD` and checks
//! the sum, then calls `SYS_EXIT` with code 7. A failed check exits with
//! `0xff`. The kernel intercepts exit and resumes its own context.

use core::ptr;

use super::gdt::{USER_CODE_SELECTOR, USER_DATA_SELECTOR};
use super::paging::layout::{USER_CODE_BASE, USER_STACK_TOP};

/// Bytes available in the user code page.
const USER_PAGE_BYTES: usize = 4096;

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

        // Clear every general-purpose register after the frame is complete,
        // so ring 3 cannot read kernel GPR state. SSE state is not cleared
        // here because the kernel does not enable CR4.OSFXSR; ring-3 SSE
        // instructions fault until SIMD context support is implemented.
        xor eax, eax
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
    // Safety: the caller checked the mappings. The assembly trampoline builds
    // the five-word `iretq` frame, clears every general-purpose register,
    // and enters ring 3 with maskable interrupts disabled.
    unsafe { nova_enter_user(entry, stack_top, 0x2) }
}

/// Enters ring 3 at the K4.10 fixed program and stack.
///
/// # Safety
///
/// The fixed user pages must be mapped with user permissions.
pub unsafe fn enter_user() -> ! {
    unsafe { enter_user_at(USER_CODE_BASE, USER_STACK_TOP) }
}
