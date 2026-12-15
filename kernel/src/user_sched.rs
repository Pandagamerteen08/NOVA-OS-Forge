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
//! does not change the existing sequential loader and isolation tests. The
//! concurrent path saves and restores the general-purpose register frame only.
//! Floating-point and SIMD state is not context-switched and the user test
//! programs use integer registers only.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use nova_sched::{MAX_TASKS, Scheduler, TaskId, TaskKind, TaskState, task_state};

use super::arch::x86_64::context::{self, Context};
use super::arch::x86_64::gdt::{USER_CODE_SELECTOR, USER_DATA_SELECTOR};
use super::arch::x86_64::loader::LoadedProgram;
use super::arch::x86_64::{interrupts, process};

/// Size of the kernel stack used to launch the first user task.
const LAUNCH_STACK_SIZE: usize = 16 * 1024;

/// Number of words in one hardware and general-purpose interrupt frame.
const FRAME_WORDS: usize = 22;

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
    /// Saved interrupt frame.
    frame: [u64; FRAME_WORDS],
}

/// Empty task slot.
const EMPTY_SLOT: UserSlot = UserSlot {
    pid: 0,
    root: 0,
    used: false,
    started: false,
    frame: [0; FRAME_WORDS],
};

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
    let (used, started, pid, root, frame) = unsafe {
        let slot = &mut *slot_pointer;
        (
            slot.used,
            slot.started,
            slot.pid,
            slot.root,
            slot.frame.as_ptr(),
        )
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

    // Safety: frame points to the 22-word static frame for the selected task.
    unsafe { nova_resume_user_frame(frame) }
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

    // Safety: CS has RPL 3, so the processor pushed the five-word
    // privilege-change frame including SS.
    let saved_ss = unsafe { core::ptr::read_volatile((frame_pointer as *const u64).add(FRAME_SS)) };

    if (saved_ss & 3) != 3 {
        return;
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
    finish_current();
    crate::process::record_exit(code);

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

    finish_current();
    let _ = crate::process::record_fault(vector, error, address, instruction_pointer);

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
            frame: user_frame(loaded.entry, loaded.stack_top),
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
        crate::serial::write_line("[SCHED] Concurrent user process test passed.");
    }

    true
}
