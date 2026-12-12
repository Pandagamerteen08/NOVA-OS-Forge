//! Cooperative kernel context switching.
//!
//! One context holds a saved stack pointer. [`switch`] saves the callee-saved
//! registers and the current stack pointer, loads the next stack pointer and
//! returns into the saved instruction stream.
//!
//! The initial frame on a new stack has this order, from the saved pointer:
//!
//! | Offset | Register or slot |
//! | --- | --- |
//! | 0 | `r15` |
//! | 8 | `r14` |
//! | 16 | `r13` |
//! | 24 | `r12` |
//! | 32 | `rbx` |
//! | 40 | `rbp` |
//! | 48 | Entry address |
//! | 56 | Padding |
//!
//! The padding keeps the entry stack at `8 mod 16`, as the System V ABI expects
//! after a call instruction. A switch never runs with interrupts enabled in the
//! current test path.

use nova_sched::initial_stack_pointer;

/// One saved kernel context.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Context {
    /// Saved stack pointer. It points at the `r15` slot.
    pub rsp: u64,
}

impl Context {
    /// Creates an empty context.
    pub const fn new() -> Self {
        Self { rsp: 0 }
    }
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_context_switch
    nova_context_switch:
        push rbp
        push rbx
        push r12
        push r13
        push r14
        push r15

        mov [rdi], rsp
        mov rsp, [rsi]

        pop r15
        pop r14
        pop r13
        pop r12
        pop rbx
        pop rbp

        ret
"#
);

unsafe extern "C" {
    fn nova_context_switch(from: *mut Context, to: *const Context);
}

/// Switches from one kernel context to another.
///
/// # Safety
///
/// - Both pointers must refer to live contexts.
/// - The target context must have a valid stack and entry or resume address.
/// - The caller must not hold references to stack data that the switch can
///   invalidate, and maskable interrupts must be disabled.
/// - The function returns only when another context switches back.
pub unsafe fn switch(from: *mut Context, to: *const Context) {
    unsafe {
        nova_context_switch(from, to);
    }
}

/// Prepares the first frame for a new kernel task.
///
/// The stack top must be 16-byte aligned. The function writes a zeroed
/// callee-saved frame and the entry address, then stores the initial stack
/// pointer in the context.
pub fn prepare(
    context: *mut Context,
    stack_top: u64,
    entry: extern "C" fn() -> !,
) -> Result<(), &'static str> {
    let pointer = initial_stack_pointer(stack_top).map_err(|error| error.description())?;
    let frame = pointer as *mut u64;

    // Safety: the frame lies in the reserved task stack and the caller passes
    // exclusive use of the context during single-core boot.
    unsafe {
        for offset in 0..6 {
            frame.add(offset).write(0);
        }

        frame.add(6).write(entry as usize as u64);

        (*context).rsp = pointer;
    }

    Ok(())
}
