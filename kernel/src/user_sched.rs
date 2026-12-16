#![cfg_attr(
    any(
        feature = "exception-test",
        feature = "page-fault-test",
        feature = "block-test"
    ),
    allow(dead_code)
)]

//! Concurrent user-process preemption on one processor.
//!
//! Two loaded user processes run in separate address spaces. Each user frame
//! keeps maskable interrupts enabled, so the calibrated local APIC timer can
//! interrupt ring 3. The interrupt entry saves the complete 22-word hardware
//! and general-purpose frame on the TSS ring-0 stack. The timer handler then
//! saves that frame in the current task record, advances the round-robin
//! scheduler, switches CR3 and resumes the selected task with `iretq`.
//!
//! A user system call runs with interrupts disabled. `SYS_EXIT` and a
//! contained user fault mark the current task finished and either resume the
//! next ready task or restore the kernel root and return to the boot test.
//!
//! The test owns its own scheduler instance and its own task slots, so it
//! does not change the existing sequential loader and isolation tests. Each
//! user slot owns an `FxSaveArea`; the concurrent path switches the complete
//! general-purpose frame and x87/SSE state with `FXSAVE`/`FXRSTOR`.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use nova_sched::{MAX_TASKS, Scheduler, TaskId, TaskKind, TaskState, task_state};
use nova_syscall::{ERROR_ARGUMENT, ERROR_FAULT, ERROR_PERMISSION, ERROR_STATE};

use super::arch::x86_64::context::{self, Context};
use super::arch::x86_64::fpu::{self, FxSaveArea};
use super::arch::x86_64::gdt::{USER_CODE_SELECTOR, USER_DATA_SELECTOR};
use super::arch::x86_64::loader::LoadedProgram;
use super::arch::x86_64::{interrupts, process};

/// Size of the kernel stack used to launch the first user task.
const LAUNCH_STACK_SIZE: usize = 16 * 1024;

/// Number of words in one hardware and general-purpose interrupt frame.
const FRAME_WORDS: usize = 22;

/// Frame word index of the saved return register (`rax`).
const FRAME_RAX: usize = 14;

/// Frame word index of the saved instruction pointer.
const FRAME_RIP: usize = 17;

/// Frame word index of the saved code segment.
const FRAME_CS: usize = 18;

/// Frame word index of the saved processor flags.
const FRAME_RFLAGS: usize = 19;

/// Frame word index of the saved user stack pointer.
const FRAME_RSP: usize = 20;

/// Frame word index of the saved stack segment.
const FRAME_SS: usize = 21;

/// Ring-3 flags with maskable interrupts enabled.
const USER_RFLAGS: u64 = 0x202;

/// Arithmetic flags and DF that ring-3 code may control across a switch.
///
/// TF, NT, RF, VM, AC, VIF, VIP and ID are cleared: the kernel has no debugger
/// or virtual-8086 path and `iretq` must never perform a task switch from a
/// user-controlled frame.
const USER_RFLAGS_MASK: u64 = 0x0cd5;

/// First non-canonical lower-half address.
const USER_ADDRESS_LIMIT: u64 = 0x0000_8000_0000_0000;

/// Added to the process identifier to form the expected user exit code.
const EXIT_STATUS_OFFSET: u64 = 10;

/// Minimum number of timer-driven user switches required by the test.
const MIN_USER_PREEMPTIONS: u64 = 6;

/// Task identifier for the first concurrent user process.
const TASK_USER_A: TaskId = 1;

/// Task identifier for the second concurrent user process.
const TASK_USER_B: TaskId = 2;

/// A 16-byte-aligned launch stack.
#[repr(align(16))]
struct LaunchStack([u8; LAUNCH_STACK_SIZE]);

/// Launch stack for the concurrent test.
static mut LAUNCH_STACK: LaunchStack = LaunchStack([0; LAUNCH_STACK_SIZE]);

/// Scheduler instance owned by the concurrent test.
static mut USER_SCHEDULER: Scheduler = Scheduler::new();

/// Per-task saved state indexed by scheduler task identifier.
static mut USER_SLOTS: [UserSlot; MAX_TASKS] = [EMPTY_SLOT; MAX_TASKS];

/// True while the concurrent user scheduler owns the processor.
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Scheduler identifier of the running user task, or zero.
static CURRENT_TASK: AtomicU64 = AtomicU64::new(0);

/// Kernel page-table root saved before the first user switch.
static KERNEL_CR3: AtomicU64 = AtomicU64::new(0);

/// Number of timer-driven switches between user tasks.
static USER_PREEMPTIONS: AtomicU64 = AtomicU64::new(0);

/// Number of contained user faults during the concurrent test.
static USER_FAULTS: AtomicU64 = AtomicU64::new(0);

/// Number of children created by the bounded spawn test.
static SPAWN_COUNT: AtomicU64 = AtomicU64::new(0);

/// Number of completed waits in the bounded spawn test.
static WAIT_COUNT: AtomicU64 = AtomicU64::new(0);

/// Number of explicit yields in the bounded spawn test.
static YIELD_COUNT: AtomicU64 = AtomicU64::new(0);

/// Number of descendant processes reaped by parent-exit cleanup.
static ORPHAN_REAPED: AtomicU64 = AtomicU64::new(0);

/// Number of descendant cleanups that failed during parent-exit cleanup.
static ORPHAN_FAILED: AtomicU64 = AtomicU64::new(0);

/// True when the next saved yield frame is corrupted to test resume validation.
static CORRUPT_SAVED_FRAME: AtomicBool = AtomicBool::new(false);

/// Boot context resumed when the concurrent test finishes or aborts.
static mut RETURN_CONTEXT: Context = Context::new();

/// Launch context that enters the first user task.
static mut LAUNCH_CONTEXT: Context = Context::new();

/// Scratch context abandoned when control returns to boot.
static mut SCRATCH_CONTEXT: Context = Context::new();

/// One saved user task.
#[derive(Clone, Copy)]
struct UserSlot {
    /// Process identifier.
    pid: u64,
    /// User page-table root.
    root: u64,
    /// The slot holds a task.
    used: bool,
    /// The process has entered its first ring-3 instruction.
    started: bool,
    /// Child PID this task is blocked waiting for, or zero.
    waiting_for: u64,
    /// Saved interrupt or syscall frame.
    frame: [u64; FRAME_WORDS],
    /// Saved x87 and SSE state owned by this task.
    fpu: FxSaveArea,
}

/// Empty task slot.
const EMPTY_SLOT: UserSlot = UserSlot {
    pid: 0,
    root: 0,
    used: false,
    started: false,
    waiting_for: 0,
    frame: [0; FRAME_WORDS],
    fpu: FxSaveArea::zeroed(),
};

/// Why a bounded spawn failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpawnError {
    /// The concurrent scheduler is not active.
    Inactive,
    /// Every scheduler task slot is in use.
    TaskFull,
    /// The process table or loader rejected the child.
    Process(crate::process::CreateError),
    /// The task could not be registered or started.
    Register,
}

/// Why a wait operation failed before it could block or return.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaitError {
    /// The concurrent scheduler is not active.
    Inactive,
    /// The child PID is zero or malformed.
    Argument,
    /// The child is not owned by the caller.
    Permission,
    /// The child process record is missing or the task cannot block.
    State,
    /// Reaping the finished child failed.
    Reap,
}

impl WaitError {
    /// Returns the syscall error value for this failure.
    pub const fn result(self) -> u64 {
        match self {
            Self::Argument | Self::Reap => ERROR_ARGUMENT,
            Self::Permission => ERROR_PERMISSION,
            Self::Inactive | Self::State => ERROR_STATE,
        }
    }
}

core::arch::global_asm!(
    r#"
    .section .text

    .global nova_resume_user_frame
    nova_resume_user_frame:
        mov rsp, rdi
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
        add rsp, 16
        iretq
"#
);

unsafe extern "C" {
    fn nova_resume_user_frame(frame: *const u64) -> !;
}

/// Returns the scheduler pointer.
fn scheduler() -> *mut Scheduler {
    core::ptr::addr_of_mut!(USER_SCHEDULER)
}

/// Returns the task-slot array pointer.
fn slots() -> *mut [UserSlot; MAX_TASKS] {
    core::ptr::addr_of_mut!(USER_SLOTS)
}

/// Returns true while the concurrent user scheduler owns the processor.
pub fn active() -> bool {
    ACTIVE.load(Ordering::SeqCst)
}

/// Normalizes the saved flags of a ring-3 frame.
const fn sanitize_user_rflags(flags: u64) -> u64 {
    (flags & USER_RFLAGS_MASK) | USER_RFLAGS
}

/// Validates a frame before it is restored with `iretq`.
///
/// Selectors must be the exact ring-3 code and data selectors, RIP and RSP
/// must be canonical lower-half addresses, and RFLAGS is reduced to the user
/// arithmetic and direction flags plus IF. A failure is contained as a fault
/// of only the offending task; the frame is never restored with `iretq`.
fn sanitize_frame(frame: &mut [u64; FRAME_WORDS]) -> Result<(), &'static str> {
    let expected_cs = u64::from(USER_CODE_SELECTOR | 3);
    let expected_ss = u64::from(USER_DATA_SELECTOR | 3);

    if frame[FRAME_CS] != expected_cs || frame[FRAME_SS] != expected_ss {
        return Err("the saved user segment selector is invalid");
    }

    if frame[FRAME_RIP] >= USER_ADDRESS_LIMIT || frame[FRAME_RSP] >= USER_ADDRESS_LIMIT {
        return Err("the saved user instruction or stack pointer is non-canonical");
    }

    frame[FRAME_RFLAGS] = sanitize_user_rflags(frame[FRAME_RFLAGS]);

    Ok(())
}

/// Validates and sanitizes the live frame of a syscall before the stub
/// returns with `iretq`.
///
/// Ring-3 callers can control arithmetic flags, DF and possibly other bits in
/// RFLAGS; NT in particular would make `iretq` attempt a task switch. A caller
/// can also place a non-canonical RSP on the hardware frame. Normal syscall
/// returns still go through the stub, so the saved flags must be normalized
/// here as well as on scheduler resume. A ring-0 `int 0x80` call has a 20-word
/// frame without RSP/SS and is left unchanged.
///
/// Returns an error when a ring-3 frame has the wrong selectors or a
/// non-canonical RIP or RSP; the caller must contain the fault, never restore
/// that frame.
pub fn sanitize_syscall_frame(frame: *mut u64) -> Result<(), &'static str> {
    if frame.is_null() {
        return Err("the syscall frame pointer is null");
    }

    // Safety: the assembly stub passes a valid frame for the caller's
    // privilege level. CS proves whether the five-word privilege frame exists.
    unsafe {
        let cs = *frame.add(FRAME_CS);

        if cs & 3 != 3 {
            // Ring-0 `int 0x80` calls have a 20-word frame and keep the kernel
            // RFLAGS image.
            return Ok(());
        }

        if cs != u64::from(USER_CODE_SELECTOR | 3) {
            return Err("the syscall user code selector is invalid");
        }

        if *frame.add(FRAME_SS) != u64::from(USER_DATA_SELECTOR | 3) {
            return Err("the syscall user stack selector is invalid");
        }

        if *frame.add(FRAME_RIP) >= USER_ADDRESS_LIMIT
            || *frame.add(FRAME_RSP) >= USER_ADDRESS_LIMIT
        {
            return Err("the syscall user instruction or stack pointer is non-canonical");
        }

        *frame.add(FRAME_RFLAGS) = sanitize_user_rflags(*frame.add(FRAME_RFLAGS));
    }

    Ok(())
}

/// Builds the first user frame for one loaded program.
fn user_frame(entry: u64, stack_top: u64) -> [u64; FRAME_WORDS] {
    let mut frame = [0u64; FRAME_WORDS];

    frame[FRAME_RIP] = entry;
    frame[FRAME_CS] = u64::from(USER_CODE_SELECTOR | 3);
    frame[FRAME_RFLAGS] = USER_RFLAGS;
    frame[FRAME_RSP] = stack_top;
    frame[FRAME_SS] = u64::from(USER_DATA_SELECTOR | 3);

    frame
}

/// Saves the current interrupt frame into one task record.
fn save_frame(task_id: TaskId, frame_pointer: u64) {
    let index = usize::from(task_id);

    if index >= MAX_TASKS || frame_pointer == 0 {
        return;
    }

    // Safety: the slot array is static, interrupts are disabled in the timer
    // handler and the frame pointer addresses the 22-word interrupt frame.
    unsafe {
        let slot = &mut (*slots())[index];

        if !slot.used {
            return;
        }

        core::ptr::copy_nonoverlapping(
            frame_pointer as *const u64,
            slot.frame.as_mut_ptr(),
            FRAME_WORDS,
        );
    }
}

/// Reports an internal failure and returns to the boot test.
fn abort(reason: &'static str) -> ! {
    unsafe {
        crate::serial::write_string("[SCHED] Concurrent user failure: ");
        crate::serial::write_line(reason);
    }

    finish_to_boot()
}

/// Restores the kernel page tables and resumes the boot test.
///
/// If execution is abandoned while a task is still marked Running, the task
/// is terminated and detached before the switch back. A Running process is
/// rejected by cleanup teardown, so leaving it Running would keep its address
/// space and frames live forever. Every exit, fault and normal abort path
/// already records its state first; this is the last-resort containment path.
fn finish_to_boot() -> ! {
    let kernel_cr3 = KERNEL_CR3.load(Ordering::SeqCst);

    if kernel_cr3 != 0 {
        // Safety: the value was the active kernel root before the first user
        // switch and the CPU has left every user address space.
        unsafe {
            process::restore(kernel_cr3);
        }
    }

    let active_pid = crate::process::active_pid();

    if active_pid != 0 {
        release_process_capabilities(active_pid);
        let _ = reap_descendants(active_pid);
        let _ = crate::process::record_fault(13, 0, 0, 0);

        if crate::process::detach_task(active_pid).is_err() {
            unsafe {
                crate::serial::write_line("[SCHED] Failed to detach an abandoned process task.");
            }
        }
    }

    let current_value = CURRENT_TASK.swap(0, Ordering::SeqCst);

    if current_value != 0
        && (current_value as usize) < MAX_TASKS
        && !discard_task_slot(current_value as TaskId)
    {
        unsafe {
            crate::serial::write_line("[SCHED] Failed to release an abandoned task slot.");
        }
    }

    ACTIVE.store(false, Ordering::SeqCst);
    crate::process::set_active_pid(0);

    // Safety: interrupts are disabled and the FPU was initialized before any
    // user task ran. The boot context must not inherit a user FPU state.
    unsafe {
        fpu::reset_current();
    }

    // Safety: the caller runs in a syscall, fault or timer handler with
    // interrupts disabled. Leave them disabled while returning to boot.
    unsafe {
        core::arch::asm!("cli", options(nomem, nostack));
    }

    // Safety: the boot context is live and the current kernel stack is
    // abandoned. Interrupts are disabled.
    unsafe {
        context::switch(
            core::ptr::addr_of_mut!(SCRATCH_CONTEXT),
            core::ptr::addr_of!(RETURN_CONTEXT),
        );
    }

    loop {
        core::hint::spin_loop();
    }
}

/// Rejects an inconsistent task slot without entering its address space.
///
/// The scheduler never resumes a slot whose process record and saved root do
/// not agree. A still-running record is faulted through the normal containment
/// path; any other inconsistent record is removed from the scheduler and left
/// for its parent or boot cleanup. The remaining ready task, if any, runs next.
fn quarantine_task_slot(task_id: TaskId, reason: &'static str) -> ! {
    unsafe {
        crate::serial::write_string("[SCHED] Concurrent user slot rejected: ");
        crate::serial::write_line(reason);
    }

    let index = usize::from(task_id);

    if index == 0 || index >= MAX_TASKS {
        abort("task identifier out of range");
    }

    let (used, pid) = unsafe {
        let slot = &(*slots())[index];
        (slot.used, slot.pid)
    };

    if !used || pid == 0 {
        if !discard_task_slot(task_id) {
            abort("the inconsistent task slot could not be released");
        }

        continue_with_next();
    }

    if crate::process::state(pid) == crate::process::ProcessState::Running {
        CURRENT_TASK.store(u64::from(task_id), Ordering::SeqCst);
        crate::process::set_active_pid(pid);
        fault_current(13, 0, 0, 0);
    }

    if !discard_task_slot(task_id) {
        abort("the inconsistent task slot could not be released");
    }

    if crate::process::detach_task(pid).is_err() {
        unsafe {
            crate::serial::write_line("[SCHED] Failed to detach an inconsistent process task.");
        }
    }

    continue_with_next()
}

/// Loads one task address space and enters ring 3 with its saved frame.
fn resume_slot(task_id: TaskId) -> ! {
    let index = usize::from(task_id);

    if index == 0 || index >= MAX_TASKS {
        abort("task identifier out of range");
    }

    // Safety: the static slot array is accessed with interrupts disabled.
    let slot_pointer = unsafe { core::ptr::addr_of_mut!((*slots())[index]) };
    let (used, started, pid, root) = unsafe {
        let slot = &*slot_pointer;
        (slot.used, slot.started, slot.pid, slot.root)
    };

    if !used || pid == 0 || root == 0 {
        quarantine_task_slot(task_id, "task slot metadata is invalid");
    }

    let process_state = crate::process::state(pid);

    if (!started && process_state != crate::process::ProcessState::Ready)
        || (started && process_state != crate::process::ProcessState::Running)
    {
        quarantine_task_slot(task_id, "task process state does not match the slot");
    }

    let Some(space) = crate::process::space(pid) else {
        quarantine_task_slot(task_id, "task address space is missing");
    };

    if space.root() != root {
        quarantine_task_slot(task_id, "task address space root does not match the slot");
    }

    CURRENT_TASK.store(u64::from(task_id), Ordering::SeqCst);

    if !started {
        if crate::process::begin(pid).is_err() {
            abort("process start failed");
        }

        // Safety: the slot array is accessed with interrupts disabled.
        unsafe {
            (*slot_pointer).started = true;
        }
    } else {
        crate::process::set_active_pid(pid);
    }

    // A saved frame is revalidated on every resume. An invalid frame is a
    // contained fault of this task only; the boot context and other tasks must
    // survive a corrupted or stale saved slot.
    let invalid_frame = unsafe { sanitize_frame(&mut (*slot_pointer).frame).is_err() };

    if invalid_frame {
        let saved_rip = unsafe { (*slot_pointer).frame[FRAME_RIP] };

        unsafe {
            crate::serial::write_line("[SCHED] Saved slot frame rejected before resume.");
        }

        fault_current(13, 0, saved_rip, 0);
    }

    // Safety: the loader verified the user root and the kernel mappings are
    // shared. Interrupts are disabled.
    let previous = unsafe { process::enter(root) };

    if KERNEL_CR3.load(Ordering::SeqCst) == 0 {
        KERNEL_CR3.store(previous, Ordering::SeqCst);
    }

    // Safety: interrupts are disabled, the FPU is initialized and the slot's
    // state was produced by FXSAVE or FxSaveArea::default_state. The frame was
    // validated above and points into the static slot.
    unsafe {
        let slot = &*slot_pointer;
        fpu::restore(&slot.fpu);
        nova_resume_user_frame(slot.frame.as_ptr())
    }
}

/// Advances the user scheduler by one timer tick.
///
/// No scheduler state changes while a task is blocked in the kernel keyboard
/// wait: the wait path keeps interrupts enabled only around `hlt`, so a timer
/// tick must not move the still-`Running` task to Ready or select another task
/// for a ring-0 frame that cannot be switched.
pub fn tick() -> Option<TaskId> {
    // Safety: the timer gate clears IF and only this single-core kernel
    // accesses the concurrent scheduler.
    if KEY_WAIT_ACTIVE.load(Ordering::SeqCst) {
        return unsafe { (*scheduler()).current() };
    }

    unsafe { (*scheduler()).tick() }
}

/// Switches from the interrupted user task to the selected task.
///
/// Called by the timer handler after it sends the local APIC end-of-interrupt.
/// The switch resumes the selected task with `iretq` and never returns on a
/// successful switch.
pub fn preempt(selected: Option<TaskId>) {
    if !active() {
        return;
    }

    let frame_pointer = interrupts::current_interrupt_frame();
    let current_value = CURRENT_TASK.load(Ordering::SeqCst);

    if frame_pointer == 0 || current_value == 0 {
        return;
    }

    let current = current_value as TaskId;

    if usize::from(current) >= MAX_TASKS {
        return;
    }

    // Only a ring-3 interrupt frame carries the CS, RFLAGS, RSP and SS
    // fields that this path saves and restores. Read and check CS first: a
    // ring-0 interrupt frame ends after RFLAGS, so SS must not be read unless
    // CS proves this is a user frame.
    //
    // This check depends on the invariant that no kernel path enables
    // maskable interrupts while ACTIVE is true; all kernel gates clear IF.
    // Safety: FRAME_CS lies inside every interrupt frame (ring 0 or ring 3)
    // while IF is clear.
    let saved_cs = unsafe { core::ptr::read_volatile((frame_pointer as *const u64).add(FRAME_CS)) };

    if (saved_cs & 3) != 3 {
        return;
    }

    // Safety: this is a ring-3 frame, interrupts are disabled, and the current
    // slot is live.
    let slot_used = unsafe { (*slots())[usize::from(current)].used };

    if !slot_used {
        return;
    }

    // Safety: CS has RPL 3, so the processor pushed the five-word
    // privilege-change frame including SS.
    let saved_ss = unsafe { core::ptr::read_volatile((frame_pointer as *const u64).add(FRAME_SS)) };
    let saved_rip =
        unsafe { core::ptr::read_volatile((frame_pointer as *const u64).add(FRAME_RIP)) };
    let saved_rsp =
        unsafe { core::ptr::read_volatile((frame_pointer as *const u64).add(FRAME_RSP)) };
    let expected_cs = u64::from(USER_CODE_SELECTOR | 3);
    let expected_ss = u64::from(USER_DATA_SELECTOR | 3);

    // A ring-3 task can change its own RSP (for example to a non-canonical
    // value) and wait for a timer tick without touching the stack. Validate
    // the live frame here, before saving or returning through `iretq`; an
    // invalid frame terminates only the offending task.
    if saved_cs != expected_cs
        || saved_ss != expected_ss
        || saved_rip >= USER_ADDRESS_LIMIT
        || saved_rsp >= USER_ADDRESS_LIMIT
    {
        fault_current(13, 0, saved_rip, 0);
    }

    // Normalize the live hardware frame before any path can return through
    // `iretq`, including the no-switch path. A user-controlled NT bit would
    // otherwise make `iretq` fault in ring 0.
    // Safety: CS and SS prove the five-word privilege frame is present.
    unsafe {
        let flags_pointer = (frame_pointer as *mut u64).add(FRAME_RFLAGS);
        let flags = core::ptr::read_volatile(flags_pointer);
        core::ptr::write_volatile(flags_pointer, sanitize_user_rflags(flags));
    }

    // Safety: this is a ring-3 frame with a live slot, interrupts are
    // disabled, and the x87/SSE state is saved before writing the frame.
    unsafe {
        let slot = &mut (*slots())[usize::from(current)];
        fpu::save(&mut slot.fpu);
    }

    save_frame(current, frame_pointer);

    let Some(next) = selected else {
        return;
    };

    if next == current || usize::from(next) >= MAX_TASKS {
        return;
    }

    // Safety: the slot array is static and the current execution context
    // holds no references into it.
    let next_used = unsafe { (*slots())[usize::from(next)].used };

    if !next_used {
        return;
    }

    USER_PREEMPTIONS.fetch_add(1, Ordering::SeqCst);

    resume_slot(next)
}

/// Finishes the running user task after `SYS_EXIT`.
pub fn exit_current(code: u64) -> ! {
    let pid = current_pid();
    finish_current();
    reap_descendants(pid);
    crate::process::record_exit(code);

    if crate::process::detach_task(pid).is_err() {
        unsafe {
            crate::serial::write_line("[SCHED] Failed to detach the exited process task.");
        }
    }

    let status = crate::process::exit_code(pid).unwrap_or(code);
    finish_for_waiter(pid, status);
    continue_with_next()
}

/// Finishes the running user task after a contained user fault.
pub fn fault_current(vector: u64, error: u64, instruction_pointer: u64, address: u64) -> ! {
    USER_FAULTS.fetch_add(1, Ordering::SeqCst);

    unsafe {
        crate::serial::write_string("[SCHED] Concurrent user fault: vector ");
        crate::write_hex_u64(vector);
        crate::serial::write_string(", error ");
        crate::write_hex_u64(error);
        crate::serial::write_string(", address ");
        crate::write_hex_u64(address);
        crate::serial::write_string(", RIP ");
        crate::write_hex_u64(instruction_pointer);
        crate::serial::write_line("");
    }

    let pid = current_pid();
    finish_current();
    reap_descendants(pid);
    let status = crate::process::record_fault(vector, error, address, instruction_pointer)
        .unwrap_or(nova_process::FAULT_EXIT_BASE | (vector & 0xff));

    if crate::process::detach_task(pid).is_err() {
        unsafe {
            crate::serial::write_line("[SCHED] Failed to detach the faulted process task.");
        }
    }

    finish_for_waiter(pid, status);
    continue_with_next()
}

/// Marks the current scheduler task finished and releases its slot.
///
/// A finished task will never be selected again. Removing its scheduler record
/// and clearing the entire saved slot lets the identifier be reused while the
/// lifecycle record remains available as an exited/faulted zombie for wait or
/// boot cleanup. The caller detaches the process record's task identifier
/// after recording the exit or fault.
fn finish_current() {
    let current_value = CURRENT_TASK.load(Ordering::SeqCst);

    if current_value == 0 {
        abort("no current task to finish");
    }

    let current = current_value as TaskId;

    if usize::from(current) == 0 || usize::from(current) >= MAX_TASKS {
        abort("current task identifier out of range");
    }

    release_process_capabilities(current_pid());

    if !discard_task_slot(current) {
        abort("scheduler finish failed");
    }

    CURRENT_TASK.store(0, Ordering::SeqCst);
}

/// Releases kernel-owned display and input capabilities held by one PID.
///
/// Called on every exit, fault and cleanup path. The services ignore a PID
/// that is not their owner, so this is safe for ordinary processes too.
fn release_process_capabilities(pid: u64) {
    if pid == 0 {
        return;
    }

    let _ = crate::display_service::release_owner(pid);
    let _ = crate::drivers::keyboard::release_input_owner(pid);
    clear_key_wait(pid);
}

/// Selects the next ready user task or returns to boot.
fn continue_with_next() -> ! {
    let next = tick();

    if let Some(task_id) = next {
        let index = usize::from(task_id);

        if index < MAX_TASKS {
            // Safety: the static slot array is read with interrupts disabled.
            let used = unsafe { (*slots())[index].used };

            if used {
                resume_slot(task_id);
            }
        }
    }

    finish_to_boot()
}

/// Returns the PID of the currently running slot, or zero.
fn current_pid() -> u64 {
    let value = CURRENT_TASK.load(Ordering::SeqCst);

    if value == 0 || value as usize >= MAX_TASKS {
        return 0;
    }

    // Safety: the slot array is static and this kernel is single-core.
    unsafe { (*slots())[value as usize].pid }
}

/// Returns the task identifier of a parent blocked for `child_pid`.
fn waiting_parent_task(child_pid: u64) -> Option<TaskId> {
    let parent_pid = crate::process::parent_pid(child_pid)?;

    if parent_pid == 0 {
        return None;
    }

    let parent_task = crate::process::task_id(parent_pid)?;
    let index = usize::from(parent_task);

    if index >= MAX_TASKS {
        return None;
    }

    // Safety: the slot array is static and interrupts are disabled.
    unsafe {
        let slot = &(*slots())[index];

        if slot.used && slot.waiting_for == child_pid {
            Some(parent_task)
        } else {
            None
        }
    }
}

/// Finishes, removes and clears one non-current task slot.
///
/// The task can be ready, blocked, running or already finished; none of those
/// states is currently executing when this helper removes a slot. A slot is
/// cleared with the full empty record only after the scheduler confirms its
/// removal, so a stale saved frame or FPU state cannot be reused by the next
/// process that takes the identifier. If removal fails after the task was
/// finished, the slot remains non-runnable and can be retried.
fn discard_task_slot(task_id: TaskId) -> bool {
    let index = usize::from(task_id);

    if index == 0 || index >= MAX_TASKS {
        return false;
    }

    // Safety: the scheduler and slot array are static and single-core.
    unsafe {
        let schedule = &mut *scheduler();

        match task_state(schedule, task_id) {
            TaskState::Empty => {}
            TaskState::Finished => {
                if schedule.remove_finished(task_id).is_err() {
                    return false;
                }
            }
            _ => {
                if schedule.finish(task_id).is_err() {
                    return false;
                }

                if schedule.remove_finished(task_id).is_err() {
                    return false;
                }
            }
        }

        (*slots())[index] = EMPTY_SLOT;
        true
    }
}

/// Returns true when no scheduler task or user slot remains allocated.
fn scheduler_is_clean() -> bool {
    // Safety: the scheduler and slot array are static and single-core.
    unsafe {
        let schedule = &*scheduler();
        let slots_clean = (&(*slots()))[1..].iter().all(|slot| !slot.used);

        slots_clean && schedule.task_count() == 0 && schedule.current().is_none()
    }
}

/// Releases every remaining scheduler task and user slot.
///
/// Used only on setup-failure cleanup after the scheduler is known not to be
/// executing a user task. Normal task exit/fault and orphan reaping release
/// their own slots through `discard_task_slot`. Returns false if any slot
/// could not be released so the caller never destroys a process whose
/// scheduler task still points at it.
fn release_all_task_slots() -> bool {
    let mut released = true;

    for index in 1..MAX_TASKS {
        let task_id = index as TaskId;
        let (used, state) = unsafe { ((*slots())[index].used, task_state(&*scheduler(), task_id)) };

        if (used || state != TaskState::Empty) && !discard_task_slot(task_id) {
            released = false;
        }
    }

    released
}

/// Releases the scheduler task state for one process during cleanup.
///
/// Called by `process::destroy_for_cleanup` before the address space is
/// touched. If the task slot cannot be cleared, the caller keeps the process
/// queued for retry instead of destroying a process that a scheduler entry
/// still references.
pub(crate) fn release_task_for_cleanup(pid: u64) -> bool {
    let Some(task_id) = crate::process::task_id(pid) else {
        return true;
    };

    if !discard_task_slot(task_id) {
        return false;
    }

    crate::process::detach_task(pid).is_ok()
}

/// Destroys one finished child through the retryable cleanup path.
///
/// The cleanup path releases the scheduler slot before touching the address
/// space, clears the process record's task identifier, and queues the PID for
/// retry when frame release fails. A failed teardown therefore stays owned
/// and retryable instead of leaving a scheduler entry pointing at freed or
/// partially released page tables.
fn destroy_finished_child(child_pid: u64) -> bool {
    crate::process::destroy_for_cleanup(child_pid).is_ok()
}

/// Terminates and reaps every live descendant of an exiting parent.
///
/// This runs on the single-core ring-0 exit or fault path after the current
/// scheduler task is finished and before the parent lifecycle record is
/// finished. Descendants are collected in post-order, so every child is
/// destroyed before its parent. The kernel root is restored before teardown
/// because the exiting parent address space is still loaded when this helper
/// starts. Each descendant is first made non-runnable and its scheduler slot
/// is cleared; only then is its process record destroyed. A failed teardown
/// leaves the descendant non-schedulable and the parent `HasChildren`, so the
/// failure is reported instead of continuing with a stale user root.
fn reap_descendants(parent_pid: u64) -> (u64, u64) {
    let mut descendants = [0u64; crate::process::MAX_PROCESSES];
    let count = crate::process::descendants(parent_pid, &mut descendants);

    if count == 0 {
        return (0, 0);
    }

    let kernel_cr3 = KERNEL_CR3.load(Ordering::SeqCst);

    if kernel_cr3 != 0 {
        // Safety: the value was the kernel root saved before the first user
        // switch and this ring-0 path is leaving the parent space for teardown.
        unsafe {
            process::restore(kernel_cr3);
        }
    }

    let mut reaped = 0u64;
    let mut failed = 0u64;

    for &child_pid in &descendants[..count] {
        release_process_capabilities(child_pid);

        if !crate::process::terminate_orphan(child_pid) {
            failed += 1;
            continue;
        }

        if !destroy_finished_child(child_pid) {
            failed += 1;
            continue;
        }

        reaped += 1;
    }

    ORPHAN_REAPED.fetch_add(reaped, Ordering::SeqCst);
    ORPHAN_FAILED.fetch_add(failed, Ordering::SeqCst);

    unsafe {
        crate::serial::write_string("[PROCESS] Orphan cleanup: reaped=");
        crate::write_number(reaped);
        crate::serial::write_string(", failed=");
        crate::write_number(failed);
        crate::serial::write_string(", parent PID ");
        crate::write_number(parent_pid);
        crate::serial::write_line("");
    }

    (reaped, failed)
}

/// Wakes a parent blocked in `SYS_WAIT`, reaps the finished child and leaves
/// the current address space before returning to the scheduler.
fn finish_for_waiter(child_pid: u64, status: u64) {
    let Some(parent_task) = waiting_parent_task(child_pid) else {
        return;
    };

    let kernel_cr3 = KERNEL_CR3.load(Ordering::SeqCst);

    if kernel_cr3 != 0 {
        // Safety: the value was the active kernel root before the first user
        // switch. Leave the child root before releasing its page tables.
        unsafe {
            process::restore(kernel_cr3);
        }
    }

    let reaped = destroy_finished_child(child_pid);

    if !reaped {
        unsafe {
            crate::serial::write_line("[PROCESS] Wait reap failed.");
        }
    }

    let index = usize::from(parent_task);

    if index >= MAX_TASKS {
        return;
    }

    // Safety: the parent slot is static and the parent is blocked. The return
    // slot is the saved rax word of its wait syscall frame.
    unsafe {
        let slot = &mut (*slots())[index];

        if slot.used && slot.waiting_for == child_pid {
            slot.waiting_for = 0;
            slot.frame[FRAME_RAX] = if reaped { status } else { ERROR_STATE };

            if (*scheduler()).wake(parent_task).is_err() {
                crate::serial::write_line("[PROCESS] Wait wake failed.");
            }
        }
    }
}

/// Creates and registers one child process from a user-supplied ELF image.
pub fn spawn(image: &[u8], parent_pid: u64) -> Result<u64, SpawnError> {
    if !active() {
        return Err(SpawnError::Inactive);
    }

    if !crate::process::retry_pending_cleanups() {
        return Err(SpawnError::Process(crate::process::CreateError::Cleanup(
            crate::arch::x86_64::process::SpaceError::ReleaseFailed,
        )));
    }

    if parent_pid == 0 {
        return Err(SpawnError::Process(crate::process::CreateError::Table(
            crate::process::ProcessError::InvalidParent,
        )));
    }

    let mut chosen = None;

    for index in 1..MAX_TASKS {
        let task_id = index as TaskId;

        // Safety: the scheduler and slot array are static and single-core.
        let free = unsafe {
            !(*slots())[index].used && task_state(&*scheduler(), task_id) == TaskState::Empty
        };

        if free {
            chosen = Some(task_id);
            break;
        }
    }

    let Some(task_id) = chosen else {
        return Err(SpawnError::TaskFull);
    };

    let (handle, loaded) =
        crate::process::create_child(image, parent_pid).map_err(SpawnError::Process)?;

    if let Err(reason) = register_task(task_id, handle.pid, &loaded) {
        let cleanup = crate::process::destroy_for_cleanup(handle.pid);

        unsafe {
            crate::serial::write_string("[PROCESS] Spawn registration failed: ");
            crate::serial::write_line(reason);

            if cleanup.is_err() {
                crate::serial::write_line(
                    "[PROCESS] Spawn registration cleanup retained for retry.",
                );
            }
        }

        return match cleanup {
            Ok(()) => Err(SpawnError::Register),
            Err(error) => Err(SpawnError::Process(crate::process::CreateError::Cleanup(
                error,
            ))),
        };
    }

    unsafe {
        crate::serial::write_string("[PROCESS] Spawned PID ");
        crate::write_number(handle.pid);
        crate::serial::write_string(" from PID ");
        crate::write_number(parent_pid);
        crate::serial::write_line("");
    }

    SPAWN_COUNT.fetch_add(1, Ordering::SeqCst);

    Ok(handle.pid)
}

/// Yields the current ring-3 task and resumes the next ready user task.
///
/// The caller's complete frame is saved in its slot before the scheduler
/// advances. A task that is the only ready task resumes itself.
pub fn yield_current(frame: *mut u64) -> ! {
    if !active() || frame.is_null() {
        abort("yield without an active user frame");
    }

    let current_value = CURRENT_TASK.load(Ordering::SeqCst);

    if current_value == 0 || current_value as usize >= MAX_TASKS {
        abort("yield without a current task");
    }

    let current = current_value as TaskId;
    YIELD_COUNT.fetch_add(1, Ordering::SeqCst);

    // The resumed frame returns the yield result in rax.
    // Safety: the frame is the live frame passed by the syscall stub and the
    // current task slot is live with interrupts disabled.
    unsafe {
        *frame.add(FRAME_RAX) = 0;
        let slot = &mut (*slots())[usize::from(current)];

        if !slot.used {
            abort("yield without a live task slot");
        }

        fpu::save(&mut slot.fpu);
    }

    save_frame(current, frame as u64);

    // Test-only corruption of the just-saved frame. The next resume must
    // reject it through the same saved-frame validation as a real corrupted
    // slot, contain the fault to this task and never enter ring 3 with it.
    if CORRUPT_SAVED_FRAME.swap(false, Ordering::SeqCst) {
        // Safety: the slot is static, live and interrupts are disabled.
        unsafe {
            (*slots())[usize::from(current)].frame[FRAME_RIP] = USER_ADDRESS_LIMIT;
        }
    }

    // Safety: the slot is static and the saved frame was just written.
    let saved_rip = unsafe { (*slots())[usize::from(current)].frame[FRAME_RIP] };

    let Some(next) = tick() else {
        fault_current(13, 0, saved_rip, 0);
    };

    let index = usize::from(next);

    if index >= MAX_TASKS {
        abort("yield selected an invalid task");
    }

    // Safety: the slot array is static and interrupts are disabled.
    let used = unsafe { (*slots())[index].used };

    if !used {
        abort("yield selected an empty task");
    }

    resume_slot(next)
}

/// Blocks the current parent until `child_pid` finishes, then returns or
/// resumes with the child's exit status in the saved return register.
pub fn wait_current(child_pid: u64, frame: *mut u64) -> Result<u64, WaitError> {
    if !active() || frame.is_null() {
        return Err(WaitError::Inactive);
    }

    let current_value = CURRENT_TASK.load(Ordering::SeqCst);

    if current_value == 0 || current_value as usize >= MAX_TASKS {
        return Err(WaitError::State);
    }

    let parent_pid = crate::process::active_pid();

    if parent_pid == 0 {
        return Err(WaitError::State);
    }

    if child_pid == 0 || child_pid == parent_pid {
        return Err(WaitError::Argument);
    }

    match crate::process::wait_status(parent_pid, child_pid) {
        Ok(Some(status)) => {
            WAIT_COUNT.fetch_add(1, Ordering::SeqCst);
            reap_child(child_pid)?;
            return Ok(status);
        }
        Ok(None) => {}
        Err(crate::process::ProcessError::NotAChild) => return Err(WaitError::Permission),
        Err(crate::process::ProcessError::InvalidParent) => return Err(WaitError::State),
        Err(crate::process::ProcessError::MissingProcess) => return Err(WaitError::Argument),
        Err(_) => return Err(WaitError::State),
    }

    let current = current_value as TaskId;
    WAIT_COUNT.fetch_add(1, Ordering::SeqCst);

    // Safety: the slot array is static, the current slot is live and
    // interrupts are disabled.
    unsafe {
        let slot = &mut (*slots())[usize::from(current)];

        if !slot.used {
            return Err(WaitError::State);
        }

        slot.waiting_for = child_pid;
        fpu::save(&mut slot.fpu);
    }

    save_frame(current, frame as u64);

    // Safety: the scheduler is single-core and interrupts are disabled.
    if unsafe { (*scheduler()).block(current) }.is_err() {
        unsafe {
            (*slots())[usize::from(current)].waiting_for = 0;
        }

        return Err(WaitError::State);
    }

    let saved_rip = unsafe { core::ptr::read_volatile(frame.add(FRAME_RIP)) };

    let Some(next) = tick() else {
        fault_current(13, 0, saved_rip, 0);
    };

    let index = usize::from(next);

    if index >= MAX_TASKS {
        abort("wait selected an invalid task");
    }

    // Safety: the slot array is static and interrupts are disabled.
    let used = unsafe { (*slots())[index].used };

    if !used {
        abort("wait selected an empty task");
    }

    resume_slot(next)
}

/// Reaps one already-finished child and releases any leftover task state.
fn reap_child(child_pid: u64) -> Result<(), WaitError> {
    if destroy_finished_child(child_pid) {
        Ok(())
    } else {
        Err(WaitError::Reap)
    }
}

/// Blocks the current terminal task until a keyboard event is available.
///
/// The caller is the `SYS_KEY_READ` syscall handler with interrupts disabled.
/// The task frame and FPU state are saved, the kernel page tables are restored
/// and the processor halts with interrupts enabled until the keyboard
/// interrupt queues an event. No busy-wait loop is used. The event is copied
/// to user memory while still in the kernel, the saved return register gets
/// the result and the task resumes at its saved ring-3 frame.
///
pub fn input_wait(frame: *mut u64, pid: u64) -> ! {
    if !active() || frame.is_null() {
        abort("keyboard wait without an active user frame");
    }

    let current_value = CURRENT_TASK.load(Ordering::SeqCst);

    if current_value == 0 || current_value as usize >= MAX_TASKS {
        abort("keyboard wait without a current task");
    }

    let current = current_value as TaskId;
    let index = usize::from(current);

    // Safety: the slot array is static, the current slot is live and
    // interrupts are disabled.
    unsafe {
        let slot = &mut (*slots())[index];

        if !slot.used {
            abort("keyboard wait without a live task slot");
        }

        fpu::save(&mut slot.fpu);
    }

    save_frame(current, frame as u64);

    let kernel_cr3 = KERNEL_CR3.load(Ordering::SeqCst);

    if kernel_cr3 != 0 {
        // Safety: the kernel root was saved before the first user switch.
        unsafe {
            process::restore(kernel_cr3);
        }
    }

    KEY_WAIT_ACTIVE.store(true, Ordering::SeqCst);

    loop {
        if crate::drivers::keyboard::input_owner() != pid {
            break;
        }

        if crate::drivers::keyboard::service_queue_len() > 0 {
            break;
        }

        // Safety: `sti; hlt` is one interrupt-enabling halt sequence. A
        // pending keyboard or timer interrupt wakes the processor without a
        // busy-wait loop, and the following `cli` restores the kernel rule
        // that syscall-side state is touched with IF clear. `tick` suppresses
        // scheduler mutation while this flag is set.
        unsafe {
            core::arch::asm!("sti; hlt", options(nomem, nostack));
            core::arch::asm!("cli", options(nomem, nostack));
        }
    }

    KEY_WAIT_ACTIVE.store(false, Ordering::SeqCst);

    let result = deliver_key_event(pid);

    // Safety: the slot array is static, interrupts are disabled and the task
    // was not removed while it was the only blocked task.
    unsafe {
        (*slots())[index].frame[FRAME_RAX] = result;
    }

    resume_slot(current)
}

/// Pops one keyboard service event for the owner and copies its ABI record.
fn deliver_key_event(pid: u64) -> u64 {
    use nova_syscall::{KEY_EVENT_BYTES, KeyEventRecord};

    if crate::drivers::keyboard::input_owner() != pid {
        return ERROR_PERMISSION;
    }

    let Some(event) = crate::drivers::keyboard::pop_service_event_for(pid) else {
        return ERROR_STATE;
    };

    let record = KeyEventRecord {
        code: event.code,
        pressed: if event.pressed { 1 } else { 0 },
        modifiers: event.modifiers,
        reserved: 0,
    };

    let bytes = record_bytes(&record);

    let Some(space) = crate::process::active_space() else {
        return ERROR_STATE;
    };

    let address = pending_key_pointer();

    if pending_key_pid() != pid || space.copy_to_user(address, &bytes).is_err() {
        return ERROR_FAULT;
    }

    KEY_EVENT_BYTES
}

/// Serializes one key event record into little-endian bytes.
fn record_bytes(record: &nova_syscall::KeyEventRecord) -> [u8; 8] {
    let code = record.code.to_le_bytes();
    let reserved = record.reserved.to_le_bytes();
    [
        code[0],
        code[1],
        record.pressed,
        record.modifiers,
        reserved[0],
        reserved[1],
        reserved[2],
        reserved[3],
    ]
}

/// True while a task is inside the kernel keyboard wait loop.
static KEY_WAIT_ACTIVE: AtomicBool = AtomicBool::new(false);

/// User destination of the current blocking keyboard read.
static KEY_WAIT_POINTER: AtomicU64 = AtomicU64::new(0);

/// PID that owns the current blocking keyboard read destination.
static KEY_WAIT_PID: AtomicU64 = AtomicU64::new(0);

fn pending_key_pointer() -> u64 {
    KEY_WAIT_POINTER.load(Ordering::SeqCst)
}

fn pending_key_pid() -> u64 {
    KEY_WAIT_PID.load(Ordering::SeqCst)
}

/// Records the validated destination of a blocking keyboard read.
pub fn set_key_wait_pointer(pid: u64, address: u64) {
    KEY_WAIT_PID.store(pid, Ordering::SeqCst);
    KEY_WAIT_POINTER.store(address, Ordering::SeqCst);
}

/// Clears the saved keyboard wait destination for one PID.
fn clear_key_wait(pid: u64) {
    if KEY_WAIT_PID.load(Ordering::SeqCst) == pid {
        KEY_WAIT_PID.store(0, Ordering::SeqCst);
        KEY_WAIT_POINTER.store(0, Ordering::SeqCst);
    }
}

/// Kernel entry that starts the first user task.
extern "C" fn launch_entry() -> ! {
    // Safety: the scheduler was started with one user task before launch.
    let current = unsafe { (*scheduler()).current() };

    match current {
        Some(task_id) => resume_slot(task_id),
        None => abort("the scheduler has no started task"),
    }
}

/// Reads the process exit code at a fixed offset.
fn expected_exit(pid: u64) -> u64 {
    pid.wrapping_add(EXIT_STATUS_OFFSET)
}

/// Resets the concurrent test state.
fn reset_state() {
    USER_PREEMPTIONS.store(0, Ordering::SeqCst);
    USER_FAULTS.store(0, Ordering::SeqCst);
    SPAWN_COUNT.store(0, Ordering::SeqCst);
    WAIT_COUNT.store(0, Ordering::SeqCst);
    YIELD_COUNT.store(0, Ordering::SeqCst);
    ORPHAN_REAPED.store(0, Ordering::SeqCst);
    ORPHAN_FAILED.store(0, Ordering::SeqCst);
    CORRUPT_SAVED_FRAME.store(false, Ordering::SeqCst);
    CURRENT_TASK.store(0, Ordering::SeqCst);
    KERNEL_CR3.store(0, Ordering::SeqCst);
    KEY_WAIT_ACTIVE.store(false, Ordering::SeqCst);
    KEY_WAIT_PID.store(0, Ordering::SeqCst);
    KEY_WAIT_POINTER.store(0, Ordering::SeqCst);

    // Safety: the boot path owns both statics and interrupts are disabled.
    unsafe {
        scheduler().write(Scheduler::new());

        let array = &mut *slots();
        array.fill(EMPTY_SLOT);
    }
}

/// Registers one loaded process as a ready user scheduler task.
///
/// Every fallible check runs before the process is marked ready or the task
/// slot is written. If marking the process ready fails after the scheduler
/// record was added, that record is finished and removed before returning the
/// error, so a failed registration cannot leak a scheduler slot.
fn register_task(task_id: TaskId, pid: u64, loaded: &LoadedProgram) -> Result<(), &'static str> {
    let index = usize::from(task_id);

    if index == 0 || index >= MAX_TASKS {
        return Err("the task identifier is outside the table");
    }

    let space = crate::process::space(pid).ok_or("the process space is missing")?;

    if !loaded.stack_top.is_multiple_of(16) {
        return Err("the user stack top is not aligned");
    }

    // Safety: the scheduler and slot array are static and single-core.
    let (slot_used, state) =
        unsafe { ((*slots())[index].used, task_state(&*scheduler(), task_id)) };

    if slot_used || state != TaskState::Empty {
        return Err("the task slot is not empty");
    }

    // Safety: the scheduler is single-core and interrupts are disabled.
    let schedule = unsafe { &mut *scheduler() };

    schedule
        .add_user(task_id, loaded.stack_top)
        .map_err(|error| error.description())?;

    if schedule.kind(task_id) != Some(TaskKind::User) {
        let _ = schedule.finish(task_id);
        let _ = schedule.remove_finished(task_id);
        return Err("the scheduler did not record a user task");
    }

    if crate::process::mark_ready(pid, task_id).is_err() {
        let _ = schedule.finish(task_id);
        let _ = schedule.remove_finished(task_id);
        return Err("the process was not marked ready");
    }

    // Safety: the slot array is static and the boot path has exclusive use.
    unsafe {
        (*slots())[index] = UserSlot {
            pid,
            root: space.root(),
            used: true,
            started: false,
            waiting_for: 0,
            frame: user_frame(loaded.entry, loaded.stack_top),
            fpu: FxSaveArea::default_state(),
        };
    }

    Ok(())
}

/// Destroys every live process created by the test and releases scheduler
/// state from a failed setup. Returns false when a process or task cleanup
/// failed and must be retried later.
fn cleanup_processes(first: u64, second: u64) -> bool {
    let mut ok = release_all_task_slots();

    for pid in [first, second] {
        release_process_capabilities(pid);

        if pid != 0 && crate::process::destroy_for_cleanup(pid).is_err() {
            ok = false;
        }
    }

    ok
}

/// Cleans up one root process after a setup failure.
fn cleanup_root_setup(pid: u64) -> bool {
    let cleaned = cleanup_processes(pid, 0);

    if !cleaned {
        unsafe {
            crate::serial::write_line("[SCHED] Root setup cleanup retained for retry.");
        }
    }

    cleaned
}

/// Prints a setup failure.
fn setup_failure(reason: &'static str) -> bool {
    unsafe {
        crate::serial::write_string("[SCHED] Concurrent user setup failed: ");
        crate::serial::write_line(reason);
    }

    false
}

/// Runs the two-process preemption test.
///
/// Returns true only when both processes ran under timer preemption, returned
/// their own process identifiers, exited with the expected codes, left the
/// kernel root active and released every owned frame.
pub fn run() -> bool {
    if active() {
        return setup_failure("the concurrent scheduler is already active");
    }

    if !crate::process::retry_pending_cleanups() {
        return setup_failure("pending process cleanup failed");
    }

    if crate::process::live_count() != 0 {
        return setup_failure("the process table is not empty");
    }

    if !scheduler_is_clean() {
        return setup_failure("scheduler task slots are not released");
    }

    reset_state();

    let baseline_frames = crate::process::allocated_frames();

    let (Some(image_a), Some(image_b)) =
        (crate::user_images::image(10), crate::user_images::image(11))
    else {
        return setup_failure("the concurrent user images are missing");
    };

    let (handle_a, loaded_a) = match crate::process::create(image_a) {
        Ok(pair) => pair,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[SCHED] Concurrent user create failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    let (handle_b, loaded_b) = match crate::process::create(image_b) {
        Ok(pair) => pair,
        Err(error) => {
            cleanup_processes(handle_a.pid, 0);

            unsafe {
                crate::serial::write_string("[SCHED] Concurrent user create failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    if let Err(reason) = register_task(TASK_USER_A, handle_a.pid, &loaded_a) {
        cleanup_processes(handle_a.pid, handle_b.pid);
        return setup_failure(reason);
    }

    if let Err(reason) = register_task(TASK_USER_B, handle_b.pid, &loaded_b) {
        cleanup_processes(handle_a.pid, handle_b.pid);
        return setup_failure(reason);
    }

    // Safety: the scheduler is single-core and the boot path owns it.
    if unsafe { (*scheduler()).start(TASK_USER_A) }.is_err() {
        cleanup_processes(handle_a.pid, handle_b.pid);
        return setup_failure("the first user task did not start");
    }

    if let Err(reason) = interrupts::start_scheduler_tick() {
        cleanup_processes(handle_a.pid, handle_b.pid);
        return setup_failure(reason);
    }

    let launch_stack_top = unsafe { core::ptr::addr_of_mut!(LAUNCH_STACK.0).cast::<u8>() as u64 }
        + LAUNCH_STACK_SIZE as u64;

    if let Err(reason) = context::prepare(
        core::ptr::addr_of_mut!(LAUNCH_CONTEXT),
        launch_stack_top,
        launch_entry,
    ) {
        interrupts::stop_scheduler_tick();
        cleanup_processes(handle_a.pid, handle_b.pid);
        return setup_failure(reason);
    }

    ACTIVE.store(true, Ordering::SeqCst);

    unsafe {
        crate::serial::write_line("[SCHED] Concurrent user process test started.");

        // Safety: both user tasks and the launch context are ready. The
        // boot stack remains live in `RETURN_CONTEXT`.
        context::switch(
            core::ptr::addr_of_mut!(RETURN_CONTEXT),
            core::ptr::addr_of!(LAUNCH_CONTEXT),
        );
    }

    // The boot stack resumes here after the last user task exits or after a
    // failure returns to boot.
    unsafe {
        core::arch::asm!("cli", options(nomem, nostack));
    }

    interrupts::stop_scheduler_tick();
    ACTIVE.store(false, Ordering::SeqCst);
    CURRENT_TASK.store(0, Ordering::SeqCst);
    crate::process::set_active_pid(0);

    let preemptions = USER_PREEMPTIONS.load(Ordering::SeqCst);
    let faults = USER_FAULTS.load(Ordering::SeqCst);
    let state_a = crate::process::state(handle_a.pid);
    let state_b = crate::process::state(handle_b.pid);
    let code_a = crate::process::exit_code(handle_a.pid).unwrap_or(u64::MAX);
    let code_b = crate::process::exit_code(handle_b.pid).unwrap_or(u64::MAX);
    let expected_a = expected_exit(handle_a.pid);
    let expected_b = expected_exit(handle_b.pid);
    let kernel_active = process::kernel_root_active();

    // Safety: the scheduler statics are owned by the boot path again. Each
    // task released its scheduler record and slot at exit, so the identifiers
    // are empty before boot destroys the lifecycle records.
    let (task_a_released, task_b_released) = unsafe {
        (
            task_state(&*scheduler(), TASK_USER_A) == TaskState::Empty
                && !(*slots())[usize::from(TASK_USER_A)].used,
            task_state(&*scheduler(), TASK_USER_B) == TaskState::Empty
                && !(*slots())[usize::from(TASK_USER_B)].used,
        )
    };

    unsafe {
        crate::serial::write_line("[SCHED] Concurrent user processes: 2");

        crate::serial::write_string("[SCHED] User preemptions: ");
        crate::write_number(preemptions);
        crate::serial::write_line("");

        crate::serial::write_string("[SCHED] User process exit codes: ");
        crate::write_number(code_a);
        crate::serial::write_string(", ");
        crate::write_number(code_b);
        crate::serial::write_line("");

        crate::serial::write_string("[SCHED] Kernel root active: ");
        crate::serial::write_line(if kernel_active { "yes" } else { "no" });
    }

    let ran_correctly = faults == 0
        && preemptions >= MIN_USER_PREEMPTIONS
        && state_a == crate::process::ProcessState::Exited
        && state_b == crate::process::ProcessState::Exited
        && code_a == expected_a
        && code_b == expected_b
        && kernel_active
        && task_a_released
        && task_b_released;

    // Attempt both cleanups even when one fails so a single error cannot
    // leave the second process and its frames allocated.
    if !cleanup_processes(handle_a.pid, handle_b.pid) {
        unsafe {
            crate::serial::write_line("[SCHED] Concurrent user cleanup failed.");
        }

        return false;
    }

    let reclaimed = crate::process::allocated_frames() == baseline_frames
        && crate::process::live_count() == 0
        && process::kernel_root_active()
        && scheduler_is_clean();

    unsafe {
        crate::serial::write_string("[SCHED] Concurrent process frames reclaimed: ");
        crate::serial::write_line(if reclaimed { "yes" } else { "no" });
    }

    if !ran_correctly || !reclaimed {
        unsafe {
            crate::serial::write_line("[SCHED] Concurrent user process test FAILED.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[SCHED] User FPU/SSE isolation: passed.");
        crate::serial::write_line("[SCHED] Concurrent user process test passed.");
    }

    true
}

/// Number of sequential children that the spawn test creates and reaps.
const SPAWN_TEST_CHILDREN: u64 = 7;

/// Number of parent/child orphan-cleanup cycles in the lifecycle test.
const ORPHAN_TEST_CYCLES: u64 = 4;

/// Image index of the invalid saved-slot resume frame test program.
const INVALID_SAVED_FRAME_IMAGE: usize = 18;

/// Evidence captured after one isolated root user-program run.
struct UserProgramRun {
    state: crate::process::ProcessState,
    exit_code: u64,
    spawned: u64,
    waited: u64,
    yielded: u64,
    faults: u64,
    orphan_reaped: u64,
    orphan_failed: u64,
    kernel_active: bool,
    task_released: bool,
    cleanup_ok: bool,
    reclaimed: bool,
}

/// Reports a spawn-test setup failure.
fn spawn_setup_failure(reason: &'static str) -> bool {
    unsafe {
        crate::serial::write_string("[PROCESS] Spawn test setup failed: ");
        crate::serial::write_line(reason);
    }

    false
}

/// Loads, runs and cleans up one isolated root user test program.
///
/// The caller must have no live process and no active user scheduler. The
/// helper resets scheduler state, starts the timer-driven ring-3 path, waits
/// for the program to exit/fault and the boot context to resume, then stops
/// the timer and releases the root process. Every scheduler task and user
/// slot must already be released before the next cycle; the process table,
/// frame allocator and kernel root must match their starting state.
fn run_user_program(image_index: usize) -> Result<UserProgramRun, &'static str> {
    if active() {
        return Err("the concurrent scheduler is already active");
    }

    if !crate::process::retry_pending_cleanups() {
        return Err("pending process cleanup failed");
    }

    if crate::process::live_count() != 0 {
        return Err("the process table is not empty");
    }

    // Do not reset over leaked scheduler state from the previous cycle. Every
    // root and child slot must already be released before a new run begins.
    if !scheduler_is_clean() {
        return Err("scheduler task slots were not released by the previous run");
    }

    reset_state();

    if image_index == INVALID_SAVED_FRAME_IMAGE {
        CORRUPT_SAVED_FRAME.store(true, Ordering::SeqCst);
    }

    let baseline_frames = crate::process::allocated_frames();
    let image = crate::user_images::image(image_index).ok_or("the test image is missing")?;
    let (handle, loaded) = crate::process::create(image).map_err(|error| error.description())?;

    if let Err(reason) = register_task(1, handle.pid, &loaded) {
        if !cleanup_root_setup(handle.pid) {
            return Err("root cleanup failed and remains pending");
        }

        return Err(reason);
    }

    // Safety: the scheduler is single-core and the boot path owns it.
    if unsafe { (*scheduler()).start(1) }.is_err() {
        if !cleanup_root_setup(handle.pid) {
            return Err("root cleanup failed and remains pending");
        }

        return Err("the test parent task did not start");
    }

    if let Err(reason) = interrupts::start_scheduler_tick() {
        if !cleanup_root_setup(handle.pid) {
            return Err("root cleanup failed and remains pending");
        }

        return Err(reason);
    }

    let launch_stack_top = unsafe { core::ptr::addr_of_mut!(LAUNCH_STACK.0).cast::<u8>() as u64 }
        + LAUNCH_STACK_SIZE as u64;

    if let Err(reason) = context::prepare(
        core::ptr::addr_of_mut!(LAUNCH_CONTEXT),
        launch_stack_top,
        launch_entry,
    ) {
        interrupts::stop_scheduler_tick();
        if !cleanup_root_setup(handle.pid) {
            return Err("root cleanup failed and remains pending");
        }

        return Err(reason);
    }

    ACTIVE.store(true, Ordering::SeqCst);

    unsafe {
        // Safety: the parent task and launch context are ready. The boot stack
        // remains live in `RETURN_CONTEXT`.
        context::switch(
            core::ptr::addr_of_mut!(RETURN_CONTEXT),
            core::ptr::addr_of!(LAUNCH_CONTEXT),
        );
    }

    unsafe {
        core::arch::asm!("cli", options(nomem, nostack));
    }

    interrupts::stop_scheduler_tick();
    ACTIVE.store(false, Ordering::SeqCst);
    CURRENT_TASK.store(0, Ordering::SeqCst);
    crate::process::set_active_pid(0);

    let state = crate::process::state(handle.pid);
    let exit_code = crate::process::exit_code(handle.pid).unwrap_or(u64::MAX);
    let spawned = SPAWN_COUNT.load(Ordering::SeqCst);
    let waited = WAIT_COUNT.load(Ordering::SeqCst);
    let yielded = YIELD_COUNT.load(Ordering::SeqCst);
    let faults = USER_FAULTS.load(Ordering::SeqCst);
    let orphan_reaped = ORPHAN_REAPED.load(Ordering::SeqCst);
    let orphan_failed = ORPHAN_FAILED.load(Ordering::SeqCst);
    let kernel_active = process::kernel_root_active();
    let task_released = scheduler_is_clean() && crate::process::task_id(handle.pid).is_none();
    let cleanup_ok = crate::process::destroy_for_cleanup(handle.pid).is_ok();
    let reclaimed = crate::process::allocated_frames() == baseline_frames
        && crate::process::live_count() == 0
        && process::kernel_root_active()
        && task_released;

    Ok(UserProgramRun {
        state,
        exit_code,
        spawned,
        waited,
        yielded,
        faults,
        orphan_reaped,
        orphan_failed,
        kernel_active,
        task_released,
        cleanup_ok,
        reclaimed,
    })
}

/// Role of one kernel-launched ring-3 process used by the Terminal security
/// self-tests or the real Terminal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ProcessRole {
    /// The persistent native Terminal. Owns the surface and keyboard queue.
    Terminal,
    /// Unauthorized probe that attempts surface and keyboard access and
    /// hostile syscall arguments. Owns nothing.
    SecurityProbe,
    /// Test Terminal variant that owns the services and exits intentionally.
    ExitTest,
    /// Test Terminal variant that owns the services and faults intentionally.
    FaultTest,
    /// Ordinary process run after the intentional Terminal exit test.
    SurvivorExit,
    /// Ordinary process run after the intentional Terminal fault test.
    SurvivorFault,
}

impl ProcessRole {
    /// True when this role receives Terminal surface and input ownership.
    const fn grants_ownership(self) -> bool {
        matches!(self, Self::Terminal | Self::ExitTest | Self::FaultTest)
    }

    /// True when the role is expected to end through a contained user fault.
    const fn expects_fault(self) -> bool {
        matches!(self, Self::FaultTest)
    }

    /// Expected exit code for roles that exit normally.
    const fn expected_exit(self) -> u64 {
        match self {
            Self::ExitTest => 23,
            _ => 0,
        }
    }

    /// Human-readable role name for non-Terminal diagnostic markers.
    const fn label(self) -> &'static str {
        match self {
            Self::Terminal => "native user-space Terminal",
            Self::SecurityProbe => "ring-3 security probe",
            Self::ExitTest => "Terminal exit test",
            Self::FaultTest => "Terminal fault test",
            Self::SurvivorExit => "survivor after exit test",
            Self::SurvivorFault => "survivor after fault test",
        }
    }
}

/// Launches the persistent native Terminal process and waits for its end.
///
/// Returns true only when the Terminal exits or faults cleanly: the kernel
/// root is active, the scheduler is empty, ownership is released and every
/// frame is reclaimed. The normal product path keeps running inside the
/// Terminal task and does not return until the process ends.
pub fn run_terminal(image: &[u8]) -> bool {
    run_single_process(image, ProcessRole::Terminal)
}

/// Runs the unauthorized ring-3 security probe.
pub fn run_security_probe(image: &[u8]) -> bool {
    run_single_process(image, ProcessRole::SecurityProbe)
}

/// Runs the Terminal variant that owns the services and exits intentionally.
pub fn run_terminal_exit_test(image: &[u8]) -> bool {
    run_single_process(image, ProcessRole::ExitTest)
}

/// Runs the Terminal variant that owns the services and faults intentionally.
pub fn run_terminal_fault_test(image: &[u8]) -> bool {
    run_single_process(image, ProcessRole::FaultTest)
}

/// Runs an ordinary survivor process after the Terminal exit test.
pub fn run_survivor_after_exit(image: &[u8]) -> bool {
    run_single_process(image, ProcessRole::SurvivorExit)
}

/// Runs an ordinary survivor process after the Terminal fault test.
pub fn run_survivor_after_fault(image: &[u8]) -> bool {
    run_single_process(image, ProcessRole::SurvivorFault)
}

/// Loads, runs and verifies cleanup for one kernel-launched ring-3 process.
fn run_single_process(image: &[u8], role: ProcessRole) -> bool {
    if active() {
        return spawn_setup_failure("the concurrent scheduler is already active");
    }

    if !crate::process::retry_pending_cleanups() {
        return spawn_setup_failure("pending process cleanup failed");
    }

    if crate::process::live_count() != 0 {
        return spawn_setup_failure("the process table is not empty");
    }

    if !scheduler_is_clean() {
        return spawn_setup_failure("scheduler task slots are not released");
    }

    if display_service_has_owner() || keyboard_has_owner() {
        return spawn_setup_failure("surface or keyboard ownership was not released");
    }

    reset_state();

    let baseline_frames = crate::process::allocated_frames();
    let (handle, loaded) = match crate::process::create(image) {
        Ok(pair) => pair,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[SEC] Create failed: ");
                crate::serial::write_line(error.description());
            }
            return false;
        }
    };

    if let Err(reason) = register_task(1, handle.pid, &loaded) {
        cleanup_root_setup(handle.pid);
        return spawn_setup_failure(reason);
    }

    // Safety: the scheduler is single-core and the boot path owns it.
    if unsafe { (*scheduler()).start(1) }.is_err() {
        cleanup_root_setup(handle.pid);
        return spawn_setup_failure("the first user task did not start");
    }

    if let Err(reason) = interrupts::start_scheduler_tick() {
        cleanup_root_setup(handle.pid);
        return spawn_setup_failure(reason);
    }

    let launch_stack_top = unsafe { core::ptr::addr_of_mut!(LAUNCH_STACK.0).cast::<u8>() as u64 }
        + LAUNCH_STACK_SIZE as u64;

    if let Err(reason) = context::prepare(
        core::ptr::addr_of_mut!(LAUNCH_CONTEXT),
        launch_stack_top,
        launch_entry,
    ) {
        interrupts::stop_scheduler_tick();
        cleanup_root_setup(handle.pid);
        return spawn_setup_failure(reason);
    }

    // Ownership is granted only here, after the process exists and the task is
    // ready, and before ring-3 code can run. A failed grant cleans up the
    // process instead of launching it without the expected capability.
    if role.grants_ownership() {
        let grant = crate::display_service::grant_owner(handle.pid)
            .map_err(|_| "the display surface ownership grant failed")
            .and_then(|_| {
                crate::drivers::keyboard::set_input_owner(handle.pid)
                    .map_err(|_| "the keyboard input ownership grant failed")
            });

        if let Err(reason) = grant {
            interrupts::stop_scheduler_tick();
            cleanup_root_setup(handle.pid);
            return spawn_setup_failure(reason);
        }

        // The capability is tied to the kernel process record, not a syscall
        // argument. Check that the live owner is accepted and a different PID
        // is rejected before any ring-3 instruction runs.
        let other_pid = handle.pid.wrapping_add(1);
        let isolated = crate::display_service::require_owner(handle.pid).is_ok()
            && crate::display_service::require_owner(other_pid) == Err(ERROR_PERMISSION)
            && crate::drivers::keyboard::input_owner() == handle.pid
            && crate::drivers::keyboard::input_owner() != other_pid;

        if !isolated {
            interrupts::stop_scheduler_tick();
            cleanup_root_setup(handle.pid);
            return spawn_setup_failure("cross-process ownership isolation check failed");
        }

        if role == ProcessRole::ExitTest {
            unsafe {
                crate::serial::write_string("[SEC] Cross-process ownership check passed: PID ");
                crate::write_number(handle.pid);
                crate::serial::write_string(" owns display and keyboard; different PID denied.");
                crate::serial::write_line("");
            }
        }
    }

    ACTIVE.store(true, Ordering::SeqCst);

    unsafe {
        if role == ProcessRole::Terminal {
            crate::serial::write_string("[TERMINAL] Launching native user-space Terminal, PID ");
        } else {
            crate::serial::write_string(
                if matches!(role, ProcessRole::ExitTest | ProcessRole::FaultTest) {
                    "[TERMINAL-TEST] Launching "
                } else {
                    "[SEC] Launching "
                },
            );
            crate::serial::write_string(role.label());
            crate::serial::write_string(", PID ");
        }
        crate::write_number(handle.pid);
        crate::serial::write_line(".");

        // Safety: the user task and launch context are ready. The boot stack
        // remains live in `RETURN_CONTEXT`.
        context::switch(
            core::ptr::addr_of_mut!(RETURN_CONTEXT),
            core::ptr::addr_of!(LAUNCH_CONTEXT),
        );
    }

    // The boot stack resumes here only after the process exits, faults or an
    // internal failure returns to boot.
    unsafe {
        core::arch::asm!("cli", options(nomem, nostack));
    }

    interrupts::stop_scheduler_tick();
    ACTIVE.store(false, Ordering::SeqCst);
    CURRENT_TASK.store(0, Ordering::SeqCst);
    crate::process::set_active_pid(0);

    // Verify the normal exit/fault path released ownership before the
    // defensive fallback runs; otherwise this fallback could hide a broken
    // capability cleanup path.
    let ownership_released_before_fallback = !display_service_has_owner() && !keyboard_has_owner();

    // Defensive release: normal exit/fault already released ownership before
    // returning to boot, and this covers any last-resort abort path.
    release_process_capabilities(handle.pid);

    let state = crate::process::state(handle.pid);
    let exit_code = crate::process::exit_code(handle.pid).unwrap_or(u64::MAX);
    let faults = USER_FAULTS.load(Ordering::SeqCst);
    let kernel_active = process::kernel_root_active();
    let task_released = scheduler_is_clean() && crate::process::task_id(handle.pid).is_none();
    let cleanup_ok = crate::process::destroy_for_cleanup(handle.pid).is_ok();
    let reclaimed = crate::process::allocated_frames() == baseline_frames
        && crate::process::live_count() == 0
        && process::kernel_root_active()
        && task_released;
    let ownership_released =
        ownership_released_before_fallback && !display_service_has_owner() && !keyboard_has_owner();
    let outcome_ok = if role.expects_fault() {
        state == crate::process::ProcessState::Faulted
            && faults == 1
            && exit_code == (nova_process::FAULT_EXIT_BASE | 0xe)
            && crate::process::last_fault_vector() == 0xe
            && crate::process::last_fault_error() == 0x6
            && crate::process::last_fault_address() == 0x60_0200_0000
    } else {
        state == crate::process::ProcessState::Exited && exit_code == role.expected_exit()
    };

    unsafe {
        if role == ProcessRole::Terminal {
            crate::serial::write_string("[TERMINAL] Terminal process ended, exit code ");
            crate::write_number(exit_code);
            crate::serial::write_string(", contained faults ");
            crate::write_number(faults);
            crate::serial::write_line("");

            crate::serial::write_string("[TERMINAL] Kernel state intact after termination: ");
            crate::serial::write_line(
                if kernel_active && reclaimed && cleanup_ok && ownership_released {
                    "yes"
                } else {
                    "no"
                },
            );
        } else {
            let prefix = if matches!(role, ProcessRole::ExitTest | ProcessRole::FaultTest) {
                "[TERMINAL-TEST] "
            } else {
                "[SEC] "
            };
            let passed = outcome_ok
                && kernel_active
                && reclaimed
                && cleanup_ok
                && ownership_released
                && task_released;

            crate::serial::write_string(prefix);
            crate::serial::write_string(role.label());
            crate::serial::write_string(": exit code ");
            crate::write_number(exit_code);
            crate::serial::write_string(", contained faults ");
            crate::write_number(faults);
            crate::serial::write_line("");

            crate::serial::write_string(prefix);
            match role {
                ProcessRole::SecurityProbe => {
                    crate::serial::write_string("Security probe cleanup verified: ");
                }
                ProcessRole::ExitTest => {
                    crate::serial::write_string("Exit test cleanup verified: ");
                }
                ProcessRole::FaultTest => {
                    crate::serial::write_string("Fault test cleanup verified: ");
                }
                ProcessRole::SurvivorExit => {
                    crate::serial::write_string("Survivor after exit cleanup verified: ");
                }
                ProcessRole::SurvivorFault => {
                    crate::serial::write_string("Survivor after fault cleanup verified: ");
                }
                ProcessRole::Terminal => {}
            }

            if passed {
                crate::serial::write_line(if role.expects_fault() {
                    "contained fault count 1, kernel state intact, frames reclaimed, ownership released."
                } else if matches!(role, ProcessRole::SurvivorExit | ProcessRole::SurvivorFault) {
                    "kernel state intact and frames reclaimed."
                } else {
                    "kernel state intact, frames reclaimed, ownership released."
                });
            } else {
                crate::serial::write_line(
                    "FAILED: state, cleanup, frames, scheduler or ownership check failed.",
                );
            }
        }
    }

    matches!(
        state,
        crate::process::ProcessState::Exited | crate::process::ProcessState::Faulted
    ) && outcome_ok
        && task_released
        && cleanup_ok
        && reclaimed
        && ownership_released
}

/// Returns true when the surface currently has an owner.
fn display_service_has_owner() -> bool {
    crate::display_service::owner_pid() != 0
}

/// Returns true when the keyboard queue currently has an owner.
fn keyboard_has_owner() -> bool {
    crate::drivers::keyboard::input_owner() != 0
}

/// Runs the bounded spawn/wait/yield tests and the orphan-cleanup tests.
///
/// The spawn parent yields once, copies its embedded child image to its stack
/// with the expected parent PID patched into a data placeholder, then spawns,
/// waits and rechecks seven sequential children. The seven cycles reuse the
/// same child scheduler and process slots, so any leaked task or process slot
/// exhausts those slots before the seventh child completes and fails the
/// test. Every child checks its exact parent PID and prints a separate marker
/// only after that check passes.
///
/// The orphan test alternates two parent programs four times. One parent exits
/// immediately after spawning a quiet child; parent-exit cleanup reaps that
/// child whether it stayed Ready or was timer-preempted and ran first. The
/// other parent yields so its child runs and finishes before the parent exits
/// without waiting. Both exercise parent-exit descendant cleanup, slot reuse,
/// frame reclamation and repeated parent/child creation.
///
/// Finally, two invalid-frame tests run. The live timer-frame test loads a
/// non-canonical user stack pointer and spins until timer preemption rejects
/// the live frame. The saved-slot test yields so the kernel saves a valid
/// frame, then corrupts the saved frame before resume; the resume path must
/// reject it with a contained vector 0xd fault. In both cases only the
/// offending task terminates, the kernel root returns, and its address space
/// and frames are reclaimed.
pub fn run_spawn_test() -> bool {
    if active() {
        return spawn_setup_failure("the concurrent scheduler is already active");
    }

    if !crate::process::retry_pending_cleanups() {
        return spawn_setup_failure("pending process cleanup failed");
    }

    if crate::process::live_count() != 0 {
        return spawn_setup_failure("the process table is not empty");
    }

    if !scheduler_is_clean() {
        return spawn_setup_failure("scheduler task slots are not released");
    }

    unsafe {
        crate::serial::write_line("[PROCESS] Spawn test started.");
    }

    let spawn_passed = match run_user_program(13) {
        Ok(run) => {
            let passed = run.state == crate::process::ProcessState::Exited
                && run.exit_code == 77
                && run.spawned == SPAWN_TEST_CHILDREN
                && run.waited == SPAWN_TEST_CHILDREN
                && run.yielded >= 1
                && run.faults == 0
                && run.orphan_reaped == 0
                && run.orphan_failed == 0
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed;

            unsafe {
                crate::serial::write_string("[PROCESS] Spawn test counters: spawned=");
                crate::write_number(run.spawned);
                crate::serial::write_string(", waited=");
                crate::write_number(run.waited);
                crate::serial::write_string(", yielded=");
                crate::write_number(run.yielded);
                crate::serial::write_line("");

                crate::serial::write_string("[PROCESS] Spawn test frames reclaimed: ");
                crate::serial::write_line(if run.reclaimed { "yes" } else { "no" });

                if passed {
                    crate::serial::write_line("[PROCESS] Spawn test passed.");
                } else {
                    crate::serial::write_line("[PROCESS] Spawn test FAILED.");
                }
            }

            passed
        }
        Err(reason) => spawn_setup_failure(reason),
    };

    unsafe {
        crate::serial::write_line("[PROCESS] Orphan lifecycle test started.");
    }

    let baseline_frames = crate::process::allocated_frames();
    let mut orphan_cycles = 0u64;
    let mut orphan_passed_cycles = 0u64;
    let mut orphan_reaped = 0u64;
    let mut orphan_failures = 0u64;

    for cycle in 0..ORPHAN_TEST_CYCLES {
        orphan_cycles += 1;

        // Even cycles end with a Ready child (exit 88, no yield). Odd cycles
        // let the child finish (exit 89, one yield) before the parent exits.
        let (image_index, expected_code, expected_yields) = if cycle % 2 == 0 {
            (14usize, 88u64, 0u64)
        } else {
            (15usize, 89u64, 1u64)
        };

        match run_user_program(image_index) {
            Ok(run) => {
                orphan_reaped += run.orphan_reaped;

                let passed = run.state == crate::process::ProcessState::Exited
                    && run.exit_code == expected_code
                    && run.spawned == 1
                    && run.waited == 0
                    && run.yielded == expected_yields
                    && run.faults == 0
                    && run.orphan_reaped == 1
                    && run.orphan_failed == 0
                    && run.kernel_active
                    && run.task_released
                    && run.cleanup_ok
                    && run.reclaimed;

                if passed {
                    orphan_passed_cycles += 1;
                } else {
                    orphan_failures += 1;
                }
            }
            Err(reason) => {
                orphan_failures += 1;

                unsafe {
                    crate::serial::write_string("[PROCESS] Orphan cycle setup failed: ");
                    crate::serial::write_line(reason);
                }
            }
        }
    }

    let frames_reclaimed = crate::process::allocated_frames() == baseline_frames
        && crate::process::live_count() == 0
        && process::kernel_root_active()
        && scheduler_is_clean();
    let orphan_passed = orphan_cycles == ORPHAN_TEST_CYCLES
        && orphan_passed_cycles == ORPHAN_TEST_CYCLES
        && orphan_reaped == ORPHAN_TEST_CYCLES
        && orphan_failures == 0
        && frames_reclaimed;

    unsafe {
        crate::serial::write_string("[PROCESS] Orphan lifecycle test counters: cycles=");
        crate::write_number(orphan_cycles);
        crate::serial::write_string(", reaped=");
        crate::write_number(orphan_reaped);
        crate::serial::write_string(", failed=");
        crate::write_number(orphan_failures);
        crate::serial::write_line("");

        crate::serial::write_string("[PROCESS] Orphan lifecycle test frames reclaimed: ");
        crate::serial::write_line(if frames_reclaimed { "yes" } else { "no" });

        if orphan_passed {
            crate::serial::write_line("[PROCESS] Orphan lifecycle test passed.");
        } else {
            crate::serial::write_line("[PROCESS] Orphan lifecycle test FAILED.");
        }
    }

    unsafe {
        crate::serial::write_line("[PROCESS] Invalid user frame test started.");
    }

    let invalid_frame_passed = match run_user_program(16) {
        Ok(run) => {
            let expected_exit = nova_process::FAULT_EXIT_BASE | 13;
            let passed = run.state == crate::process::ProcessState::Faulted
                && run.exit_code == expected_exit
                && run.faults == 1
                && run.spawned == 0
                && run.waited == 0
                && run.yielded == 0
                && run.orphan_reaped == 0
                && run.orphan_failed == 0
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed;

            unsafe {
                crate::serial::write_string("[PROCESS] Invalid user frame test frames reclaimed: ");
                crate::serial::write_line(if run.reclaimed { "yes" } else { "no" });

                if passed {
                    crate::serial::write_line("[PROCESS] Invalid user frame test passed.");
                } else {
                    crate::serial::write_line("[PROCESS] Invalid user frame test FAILED.");
                }
            }

            passed
        }
        Err(reason) => {
            unsafe {
                crate::serial::write_string("[PROCESS] Invalid user frame test setup failed: ");
                crate::serial::write_line(reason);
            }

            false
        }
    };

    unsafe {
        crate::serial::write_line("[PROCESS] Invalid saved slot frame test started.");
    }

    let invalid_saved_frame_passed = match run_user_program(INVALID_SAVED_FRAME_IMAGE) {
        Ok(run) => {
            let expected_exit = nova_process::FAULT_EXIT_BASE | 13;
            let passed = run.state == crate::process::ProcessState::Faulted
                && run.exit_code == expected_exit
                && run.faults == 1
                && run.spawned == 0
                && run.waited == 0
                && run.yielded == 1
                && run.orphan_reaped == 0
                && run.orphan_failed == 0
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed;

            unsafe {
                crate::serial::write_string(
                    "[PROCESS] Invalid saved slot frame test frames reclaimed: ",
                );
                crate::serial::write_line(if run.reclaimed { "yes" } else { "no" });

                if passed {
                    crate::serial::write_line("[PROCESS] Invalid saved slot frame test passed.");
                } else {
                    crate::serial::write_line("[PROCESS] Invalid saved slot frame test FAILED.");
                }
            }

            passed
        }
        Err(reason) => {
            unsafe {
                crate::serial::write_string(
                    "[PROCESS] Invalid saved slot frame test setup failed: ",
                );
                crate::serial::write_line(reason);
            }

            false
        }
    };

    spawn_passed && orphan_passed && invalid_frame_passed && invalid_saved_frame_passed
}
