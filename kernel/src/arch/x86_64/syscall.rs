//! Kernel syscall entry through the `int 0x80` gate.
//!
//! The caller puts the number in `rax` and up to three arguments in `rdi`,
//! `rsi` and `rdx`. The stub saves the callee-saved registers, moves the
//! arguments into the SysV argument registers, calls the Rust handler and
//! returns the result in `rax` with `iretq`.
//!
//! The gate is an interrupt gate, so `IF` is clear during the handler. A timer
//! interrupt cannot preempt a running syscall.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use nova_syscall::{
    ERROR_ARGUMENT, ERROR_FAULT, ERROR_INVALID, ERROR_STATE, MAX_WRITE_BYTES, SYS_EXIT, SYS_GETPID,
    SYS_WRITE, dispatch, is_error,
};

use super::idt;

/// Vector used by the software syscall gate.
pub const SYSCALL_VECTOR: u8 = 0x80;

/// Number of syscalls that reached the kernel handler.
pub static SYSCALL_CALLS: AtomicU64 = AtomicU64::new(0);

/// Number of unknown syscall numbers.
pub static SYSCALL_ERRORS: AtomicU64 = AtomicU64::new(0);

/// Last result returned to a caller.
pub static SYSCALL_LAST_RESULT: AtomicU64 = AtomicU64::new(0);

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_syscall_stub
    nova_syscall_stub:
        // A ring-3 caller can set DF with `std`. Clear it before entering
        // Rust so compiler-generated string operations run forward. The
        // saved RFLAGS on the interrupt frame still restore the user's DF.
        cld

        push rbp
        push rbx
        push r12
        push r13
        push r14
        push r15

        // rbx is saved above. Use it to recover the stack after the call.
        mov rbx, rsp

        // The caller uses (rax, rdi, rsi, rdx). The Rust handler wants
        // (rdi, rsi, rdx, rcx).
        mov rcx, rdx
        mov rdx, rsi
        mov rsi, rdi
        mov rdi, rax

        and rsp, -16
        call nova_syscall_handler
        mov rsp, rbx

        // Keep the result while the callee-saved registers are restored.
        mov r11, rax

        pop r15
        pop r14
        pop r13
        pop r12
        pop rbx
        pop rbp

        mov rax, r11
        iretq
"#
);

unsafe extern "C" {
    fn nova_syscall_stub();
}

/// Installs the syscall gate.
///
/// The permanent IDT must be active and maskable interrupts must be disabled.
pub fn initialize() -> Result<(), &'static str> {
    let stub = stub_address();

    // Safety: the IDT is active and the caller keeps interrupts disabled.
    unsafe {
        idt::install_user_interrupt_gate(SYSCALL_VECTOR, stub, 0)?;
    }

    let gate = idt::gate(SYSCALL_VECTOR as usize);

    // DPL 3 lets ring-3 code execute `int 0x80`.
    if !gate.is_present() || gate.handler() != stub || gate.attributes() & 0x60 != 0x60 {
        return Err("the syscall gate did not install");
    }

    Ok(())
}

/// Returns the syscall stub address.
pub fn stub_address() -> u64 {
    nova_syscall_stub as *const () as u64
}

/// Runs one syscall from kernel code.
///
/// The gate must be installed by [`initialize`].
///
/// # Safety
///
/// The syscall gate must be installed and the caller must accept that the
/// caller-saved registers `rax`, `rdi`, `rsi`, `rdx`, `rcx`, `r8`, `r9`, `r10`
/// and `r11` may change and that the handler may modify memory. Callee-saved
/// registers `rbx`, `rbp` and `r12` through `r15` are preserved by the stub.
pub unsafe fn invoke(number: u64, a: u64, b: u64, c: u64) -> u64 {
    let result: u64;

    // Safety: the syscall gate is installed. The stub and the SysV C handler
    // clobber every caller-saved register; all of them are declared here so
    // the compiler cannot keep a live value in one across the call.
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            inlateout("rdi") a => _,
            inlateout("rsi") b => _,
            inlateout("rdx") c => _,
            lateout("rcx") _,
            lateout("r8") _,
            lateout("r9") _,
            lateout("r10") _,
            lateout("r11") _,
        );
    }

    result
}

/// Receives one syscall from assembly.
#[unsafe(no_mangle)]
pub extern "C" fn nova_syscall_handler(number: u64, a: u64, b: u64, c: u64) -> u64 {
    // A ring-3 program cannot return through this handler. The kernel saves
    // its own boot context and resumes it with this switch.
    if number == SYS_EXIT {
        SYSCALL_CALLS.fetch_add(1, Ordering::SeqCst);
        crate::sched::user_exit(a);
    }

    let result = match number {
        SYS_GETPID => getpid(),
        SYS_WRITE => write_user(a, b),
        _ => dispatch(number, a, b, c),
    };

    SYSCALL_CALLS.fetch_add(1, Ordering::SeqCst);
    SYSCALL_LAST_RESULT.store(result, Ordering::SeqCst);

    if is_error(result) {
        let errors = SYSCALL_ERRORS.fetch_add(1, Ordering::SeqCst) + 1;

        if result == ERROR_INVALID && errors == 1 {
            unsafe {
                crate::serial::write_string("[SYSCALL] Unknown syscall number: ");
                crate::write_number(number);
                crate::serial::write_line("");
            }
        }
    }

    result
}

/// Returns the calling process identifier.
fn getpid() -> u64 {
    let pid = crate::process::active_pid();

    if pid == 0 { ERROR_STATE } else { pid }
}

/// Copies one validated user buffer to the serial console.
///
/// The pointer is never dereferenced directly. The active process page tables
/// must map every byte as user readable.
fn write_user(address: u64, length: u64) -> u64 {
    if length == 0 || length > MAX_WRITE_BYTES {
        return ERROR_ARGUMENT;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };

    let mut buffer = [0u8; MAX_WRITE_BYTES as usize];
    let bytes = &mut buffer[..length as usize];

    if space.copy_from_user(address, bytes).is_err() {
        return ERROR_FAULT;
    }

    for byte in bytes {
        // Safety: COM1 is initialized before the syscall gate is installed.
        unsafe {
            crate::serial::write_byte(*byte);
        }
    }

    length
}
