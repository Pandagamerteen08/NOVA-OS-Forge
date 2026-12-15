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
use nova_syscall::{ERROR_ARGUMENT, ERROR_PERMISSION, ERROR_STATE};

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

impl SpawnError {
    /// Returns the syscall error value for this failure.
    pub const fn result(self) -> u64 {
        match self {
            Self::Inactive | Self::TaskFull | Self::Register => ERROR_STATE,
            Self::Process(_) => ERROR_ARGUMENT,
        }
    }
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
/// arithmetic and direction flags plus IF. A failure is a kernel invariant
/// violation and must return to boot instead of restoring the frame.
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
fn finish_to_boot() -> ! {
    CURRENT_TASK.store(0, Ordering::SeqCst);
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

    let kernel_cr3 = KERNEL_CR3.load(Ordering::SeqCst);

    if kernel_cr3 != 0 {
        // Safety: the value was the active kernel root before the first user
        // switch and the CPU has left every user address space.
        unsafe {
            process::restore(kernel_cr3);
        }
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

/// Loads one task address space and enters ring 3 with its saved frame.
fn resume_slot(task_id: TaskId) -> ! {
    let index = usize::from(task_id);

    if index >= MAX_TASKS {
        abort("task identifier out of range");
    }

    // Safety: the static slot array is accessed with interrupts disabled.
    let slot_pointer = unsafe { core::ptr::addr_of_mut!((*slots())[index]) };
    let (used, started, pid, root) = unsafe {
        let slot = &mut *slot_pointer;

        if slot.used && sanitize_frame(&mut slot.frame).is_err() {
            abort("saved user frame validation failed");
        }

        (slot.used, slot.started, slot.pid, slot.root)
    };

    if !used {
        abort("task slot is empty");
    }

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

    CURRENT_TASK.store(u64::from(task_id), Ordering::SeqCst);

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
pub fn tick() -> Option<TaskId> {
    // Safety: the timer gate clears IF and only this single-core kernel
    // accesses the concurrent scheduler.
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
    crate::process::record_exit(code);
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
    let status = crate::process::record_fault(vector, error, address, instruction_pointer)
        .unwrap_or(nova_process::FAULT_EXIT_BASE | (vector & 0xff));
    finish_for_waiter(pid, status);

    continue_with_next()
}

/// Marks the current scheduler task finished.
fn finish_current() {
    let current_value = CURRENT_TASK.load(Ordering::SeqCst);

    if current_value == 0 {
        abort("no current task to finish");
    }

    let current = current_value as TaskId;

    if usize::from(current) >= MAX_TASKS {
        abort("current task identifier out of range");
    }

    // Safety: the scheduler is single-core and interrupts are disabled.
    let result = unsafe { (*scheduler()).finish(current) };

    if result.is_err() {
        abort("scheduler finish failed");
    }

    CURRENT_TASK.store(0, Ordering::SeqCst);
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

/// Releases a finished task slot so its identifier can be reused.
fn release_task_slot(task_id: TaskId) {
    let index = usize::from(task_id);

    if index >= MAX_TASKS {
        return;
    }

    // Safety: the scheduler and slot array are static and single-core.
    unsafe {
        if (*scheduler()).remove_finished(task_id).is_ok() {
            (*slots())[index].used = false;
            (*slots())[index].waiting_for = 0;
        }
    }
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

    let child_task = crate::process::task_id(child_pid);
    let reaped = crate::process::destroy(child_pid).is_ok();

    if reaped {
        if let Some(task_id) = child_task {
            release_task_slot(task_id);
        }
    } else {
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
            let _ = (*scheduler()).wake(parent_task);
        }
    }
}

/// Creates and registers one child process from a user-supplied ELF image.
pub fn spawn(image: &[u8], parent_pid: u64) -> Result<u64, SpawnError> {
    if !active() {
        return Err(SpawnError::Inactive);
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
        let _ = crate::process::destroy(handle.pid);

        unsafe {
            crate::serial::write_string("[PROCESS] Spawn registration failed: ");
            crate::serial::write_line(reason);
        }

        return Err(SpawnError::Register);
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

    let Some(next) = tick() else {
        finish_to_boot();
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

    let Some(next) = tick() else {
        abort("wait has no runnable task");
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

/// Reaps one already-finished child and releases its scheduler slot.
fn reap_child(child_pid: u64) -> Result<(), WaitError> {
    let task_id = crate::process::task_id(child_pid);

    if crate::process::destroy(child_pid).is_err() {
        return Err(WaitError::Reap);
    }

    if let Some(task_id) = task_id {
        release_task_slot(task_id);
    }

    Ok(())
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
    CURRENT_TASK.store(0, Ordering::SeqCst);
    KERNEL_CR3.store(0, Ordering::SeqCst);

    // Safety: the boot path owns both statics and interrupts are disabled.
    unsafe {
        scheduler().write(Scheduler::new());

        let array = &mut *slots();
        array.fill(EMPTY_SLOT);
    }
}

/// Registers one loaded process as a ready user scheduler task.
fn register_task(task_id: TaskId, pid: u64, loaded: &LoadedProgram) -> Result<(), &'static str> {
    let space = crate::process::space(pid).ok_or("the process space is missing")?;

    if !loaded.stack_top.is_multiple_of(16) {
        return Err("the user stack top is not aligned");
    }

    crate::process::mark_ready(pid, task_id).map_err(|_| "the process was not marked ready")?;

    // Safety: the scheduler is single-core and interrupts are disabled.
    let schedule = unsafe { &mut *scheduler() };

    schedule
        .add_user(task_id, loaded.stack_top)
        .map_err(|error| error.description())?;

    if schedule.kind(task_id) != Some(TaskKind::User) {
        return Err("the scheduler did not record a user task");
    }

    let index = usize::from(task_id);

    if index >= MAX_TASKS {
        return Err("the task identifier is outside the table");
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

/// Destroys every live process created by the test.
fn cleanup_processes(first: u64, second: u64) {
    if first != 0 {
        let _ = crate::process::destroy(first);
    }

    if second != 0 {
        let _ = crate::process::destroy(second);
    }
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

    if crate::process::live_count() != 0 {
        return setup_failure("the process table is not empty");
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

    // Safety: the scheduler statics are owned by the boot path again.
    let (task_a_finished, task_b_finished) = unsafe {
        (
            task_state(&*scheduler(), TASK_USER_A) == TaskState::Finished,
            task_state(&*scheduler(), TASK_USER_B) == TaskState::Finished,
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
        && task_a_finished
        && task_b_finished;

    // Attempt both cleanups even when one fails so a single error cannot
    // leave the second process and its frames allocated.
    let cleanup_a = crate::process::destroy(handle_a.pid);
    let cleanup_b = crate::process::destroy(handle_b.pid);

    if cleanup_a.is_err() || cleanup_b.is_err() {
        unsafe {
            crate::serial::write_line("[SCHED] Concurrent user cleanup failed.");
        }

        return false;
    }

    let reclaimed = crate::process::allocated_frames() == baseline_frames
        && crate::process::live_count() == 0
        && process::kernel_root_active();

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

/// Reports a spawn-test setup failure.
fn spawn_setup_failure(reason: &'static str) -> bool {
    unsafe {
        crate::serial::write_string("[PROCESS] Spawn test setup failed: ");
        crate::serial::write_line(reason);
    }

    false
}

/// Runs one bounded dynamic child-process test.
///
/// The parent yields once, spawns a child from a user ELF image, blocks in
/// `SYS_WAIT`, checks the child status and exits with code 77. The test checks
/// the counters, the child reclamation and exact frame accounting.
pub fn run_spawn_test() -> bool {
    if active() {
        return spawn_setup_failure("the concurrent scheduler is already active");
    }

    if crate::process::live_count() != 0 {
        return spawn_setup_failure("the process table is not empty");
    }

    reset_state();

    let baseline_frames = crate::process::allocated_frames();

    let Some(image) = crate::user_images::image(13) else {
        return spawn_setup_failure("the spawn test image is missing");
    };

    let (handle, loaded) = match crate::process::create(image) {
        Ok(pair) => pair,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[PROCESS] Spawn parent create failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    if let Err(reason) = register_task(1, handle.pid, &loaded) {
        let _ = crate::process::destroy(handle.pid);
        return spawn_setup_failure(reason);
    }

    // Safety: the scheduler is single-core and the boot path owns it.
    if unsafe { (*scheduler()).start(1) }.is_err() {
        let _ = crate::process::destroy(handle.pid);
        return spawn_setup_failure("the spawn parent task did not start");
    }

    if let Err(reason) = interrupts::start_scheduler_tick() {
        let _ = crate::process::destroy(handle.pid);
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
        let _ = crate::process::destroy(handle.pid);
        return spawn_setup_failure(reason);
    }

    ACTIVE.store(true, Ordering::SeqCst);

    unsafe {
        crate::serial::write_line("[PROCESS] Spawn test started.");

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

    let spawned = SPAWN_COUNT.load(Ordering::SeqCst);
    let waited = WAIT_COUNT.load(Ordering::SeqCst);
    let yielded = YIELD_COUNT.load(Ordering::SeqCst);
    let state = crate::process::state(handle.pid);
    let code = crate::process::exit_code(handle.pid).unwrap_or(u64::MAX);
    let kernel_active = process::kernel_root_active();
    let task_finished = unsafe { task_state(&*scheduler(), 1) == TaskState::Finished };
    let cleanup_ok = crate::process::destroy(handle.pid).is_ok();
    let reclaimed = crate::process::allocated_frames() == baseline_frames
        && crate::process::live_count() == 0
        && process::kernel_root_active();

    unsafe {
        crate::serial::write_string("[PROCESS] Spawn test counters: spawned=");
        crate::write_number(spawned);
        crate::serial::write_string(", waited=");
        crate::write_number(waited);
        crate::serial::write_string(", yielded=");
        crate::write_number(yielded);
        crate::serial::write_line("");

        crate::serial::write_string("[PROCESS] Spawn test frames reclaimed: ");
        crate::serial::write_line(if reclaimed { "yes" } else { "no" });
    }

    let passed = state == crate::process::ProcessState::Exited
        && code == 77
        && spawned == 1
        && waited == 1
        && yielded >= 1
        && kernel_active
        && task_finished
        && cleanup_ok
        && reclaimed;

    unsafe {
        if passed {
            crate::serial::write_line("[PROCESS] Spawn test passed.");
        } else {
            crate::serial::write_line("[PROCESS] Spawn test FAILED.");
        }
    }

    passed
}
