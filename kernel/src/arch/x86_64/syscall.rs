//! Kernel syscall entry through the `int 0x80` gate.
//!
//! The entry stub builds the same 22-word register frame as an interrupt gate
//! and passes it to the Rust handler. Normal calls restore every register and
//! return with `iretq`. `SYS_EXIT`, `SYS_YIELD` and a blocking `SYS_WAIT`
//! abandon the syscall stack after saving the user frame and resume through the
//! concurrent user scheduler instead.
//!
//! The gate is an interrupt gate, so `IF` is clear during the handler. A timer
//! interrupt cannot preempt a running syscall.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use nova_syscall::{
    ERROR_ARGUMENT, ERROR_FAULT, ERROR_INVALID, ERROR_STATE, MAX_SPAWN_IMAGE_BYTES,
    MAX_WRITE_BYTES, SYS_EXIT, SYS_GETPID, SYS_GETPPID, SYS_SPAWN, SYS_WAIT, SYS_WRITE, SYS_YIELD,
    dispatch, is_error,
};

use super::idt;

/// Vector used by the software syscall gate.
pub const SYSCALL_VECTOR: u8 = 0x80;

/// Frame index of the saved first argument (`rdi`).
const FRAME_ARG_A: usize = 9;

/// Frame index of the saved second argument (`rsi`).
const FRAME_ARG_B: usize = 10;

/// Frame index of the saved third argument (`rdx`).
const FRAME_ARG_C: usize = 11;

/// Frame index of the saved return register (`rax`).
const FRAME_RESULT: usize = 14;

/// Bounded copy buffer for one `SYS_SPAWN` image. The syscall runs with
/// interrupts disabled on one processor, so this static buffer has one owner.
static mut SPAWN_IMAGE: [u8; MAX_SPAWN_IMAGE_BYTES as usize] = [0; MAX_SPAWN_IMAGE_BYTES as usize];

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

        // Build the normal 22-word interrupt frame. The CPU has already
        // pushed RIP, CS, RFLAGS (and RSP, SS for a ring-3 caller). Push the
        // normalized vector/error pair and every general register below it.
        push 0
        push 0x80
        push rax
        push rbx
        push rcx
        push rdx
        push rsi
        push rdi
        push rbp
        push r8
        push r9
        push r10
        push r11
        push r12
        push r13
        push r14
        push r15

        // rbx is saved in the frame. Use it to recover the frame pointer after
        // the Rust handler returns.
        mov rbx, rsp
        mov rdi, rsp
        and rsp, -16
        call nova_syscall_handler
        mov rsp, rbx

        pop r15
        pop r14
        pop r13
        pop r12
        pop r11
        pop r10
        pop r9
        pop r8
        pop rbp
        pop rdi
        pop rsi
        pop rdx
        pop rcx
        pop rbx
        pop rax

        // Drop the normalized vector/error pair and return to the caller.
        add rsp, 16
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

/// Receives one syscall frame from assembly.
///
/// The frame pointer points at the saved `r15` word. The handler writes the
/// normal return value into the saved `rax` slot. Exit, yield and a blocking
/// wait never return through this path.
#[unsafe(no_mangle)]
pub extern "C" fn nova_syscall_handler(frame: *mut u64) -> u64 {
    if frame.is_null() {
        return ERROR_STATE;
    }

    if let Err(reason) = crate::user_sched::sanitize_syscall_frame(frame) {
        if crate::user_sched::active() {
            // Safety: the frame is the live ring-3 frame; its saved RIP is read
            // only for the fault record before the task is terminated.
            let instruction_pointer = unsafe { *frame.add(17) };
            crate::user_sched::fault_current(13, 0, instruction_pointer, 0);
        }

        unsafe {
            crate::serial::write_string("[SYSCALL] Rejected user frame: ");
            crate::serial::write_line(reason);
        }

        crate::halt();
    }

    // Safety: the assembly stub built a valid 22-word frame for a ring-3
    // caller, or a valid 20-word frame for a ring-0 caller. Normal calls only
    // read the saved general registers at indices below 17.
    let (number, a, b, c) = unsafe {
        (
            *frame.add(FRAME_RESULT),
            *frame.add(FRAME_ARG_A),
            *frame.add(FRAME_ARG_B),
            *frame.add(FRAME_ARG_C),
        )
    };

    SYSCALL_CALLS.fetch_add(1, Ordering::SeqCst);

    if number == SYS_EXIT {
        // A ring-3 program cannot return through this handler. The kernel
        // saves its own boot context and resumes it with this switch.
        crate::sched::user_exit(a);
    }

    let result = match number {
        SYS_GETPID => getpid(),
        SYS_GETPPID => getppid(),
        SYS_WRITE => write_user(a, b),
        SYS_YIELD => {
            if crate::user_sched::active() {
                crate::user_sched::yield_current(frame);
            } else {
                ERROR_STATE
            }
        }
        SYS_SPAWN => spawn_child(a, b),
        SYS_WAIT => wait_child(a, frame),
        _ => dispatch(number, a, b, c),
    };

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

    // Safety: the frame is live on the kernel stack until assembly restores it.
    unsafe {
        *frame.add(FRAME_RESULT) = result;
    }

    result
}

/// Returns the calling process identifier.
fn getpid() -> u64 {
    let pid = crate::process::active_pid();

    if pid == 0 { ERROR_STATE } else { pid }
}

/// Returns the calling process's parent identifier.
fn getppid() -> u64 {
    let pid = crate::process::active_pid();

    if pid == 0 {
        return ERROR_STATE;
    }

    crate::process::parent_pid(pid).unwrap_or(0)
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

/// Copies and loads one user-supplied ELF64 image as a child process.
fn spawn_child(address: u64, length: u64) -> u64 {
    if !crate::user_sched::active() {
        return ERROR_STATE;
    }

    if length == 0 || length > MAX_SPAWN_IMAGE_BYTES {
        return ERROR_ARGUMENT;
    }

    let parent_pid = crate::process::active_pid();

    if parent_pid == 0 {
        return ERROR_STATE;
    }

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };

    let length = length as usize;

    // Safety: the syscall runs on one processor with interrupts disabled. The
    // static buffer is used only for this one synchronous load.
    let image = unsafe { &mut *core::ptr::addr_of_mut!(SPAWN_IMAGE) };
    let bytes = &mut image[..length];

    if space.copy_from_user(address, bytes).is_err() {
        return ERROR_FAULT;
    }

    match crate::user_sched::spawn(bytes, parent_pid) {
        Ok(pid) => pid,
        Err(error) => error.result(),
    }
}

/// Waits for and reaps one child process.
fn wait_child(pid: u64, frame: *mut u64) -> u64 {
    if !crate::user_sched::active() {
        return ERROR_STATE;
    }

    match crate::user_sched::wait_current(pid, frame) {
        Ok(status) => status,
        Err(error) => error.result(),
    }
}
