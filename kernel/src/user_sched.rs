#![cfg_attr(
    any(
        feature = "exception-test",
        feature = "page-fault-test",
        feature = "block-test"
    ),
    allow(dead_code)
)]

//! Concurrent user scheduling, blocking waits, idle scheduling and timer preemption.
//!
//! One fixed-capacity scheduler owns user tasks on the bootstrap processor.
//! Every slot keeps its CR3 root, a validated 22-word ring-3 frame and an eager
//! `FxSaveArea`; switching saves and restores all three. Ring-3 timer entry
//! validates and saves the live frame before any scheduler mutation, sends EOI
//! before a switch or containment action, and keeps bounded ring-0 syscall and
//! interrupt paths non-preemptible.
//!
//! Syscalls park a task with a fixed wait descriptor (`Blocked` or `Sleeping`)
//! and abandon the shared TSS ring-0 stack; the task resumes later through its
//! saved ring-3 frame. When no ready task exists, a dedicated idle stack runs a
//! contiguous `sti; hlt; cli` loop while waiting tasks remain. Keyboard IRQ
//! handling only queues an event and wakes the exact blocked owner; user-memory
//! copy and completion run in scheduler/resume context. Cleanup clears waits and
//! capabilities before releasing slots, and contained faults quiesce all state
//! before returning to boot.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use nova_sched::{
    KeyboardWaitDecision, MAX_TASKS, Scheduler, TaskId, TaskKind, TaskState, WaitDescriptor,
    keyboard_completion_decision, keyboard_wake_matches, task_state,
};
use nova_syscall::{
    ERROR_ARGUMENT, ERROR_FAULT, ERROR_PERMISSION, ERROR_STATE, KEY_EVENT_BYTES, KeyEventRecord,
};

use super::arch::x86_64::context::{self, Context};
use super::arch::x86_64::fpu::{self, FxSaveArea};
use super::arch::x86_64::gdt::{USER_CODE_SELECTOR, USER_DATA_SELECTOR};
use super::arch::x86_64::loader::LoadedProgram;
use super::arch::x86_64::{interrupts, process};

/// Size of the kernel stack used to launch the first user task.
const LAUNCH_STACK_SIZE: usize = 16 * 1024;

/// Size of the dedicated idle kernel stack.
const IDLE_STACK_SIZE: usize = 16 * 1024;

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

/// Test-only ticks before a manual boot synthesizes a key wake for the
/// blocking-input self-test when QEMU/OVMF did not inject a real key.
const BLOCKING_FALLBACK_TICKS: u64 = 250;

/// Task identifier for the first concurrent user process.
const TASK_USER_A: TaskId = 1;

/// Task identifier for the second concurrent user process.
const TASK_USER_B: TaskId = 2;

/// A 16-byte-aligned launch stack.
#[repr(align(16))]
struct LaunchStack([u8; LAUNCH_STACK_SIZE]);

/// Launch stack for the concurrent test.
static mut LAUNCH_STACK: LaunchStack = LaunchStack([0; LAUNCH_STACK_SIZE]);

/// A 16-byte-aligned idle stack, reset to its top on every idle entry.
#[repr(align(16))]
struct IdleStack([u8; IDLE_STACK_SIZE]);

/// Dedicated idle stack, separate from the single TSS ring-0 stack.
static mut IDLE_STACK: IdleStack = IdleStack([0; IDLE_STACK_SIZE]);

/// True while the processor is running the dedicated idle loop.
static IDLE_ACTIVE: AtomicBool = AtomicBool::new(false);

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

/// Test-only: corrupt the next saved MXCSR value before resume validation.
static CORRUPT_SAVED_MXCSR: AtomicBool = AtomicBool::new(false);

/// Test-only: make the next keyboard wait completion use an invalid address.
static CORRUPT_KEY_DESTINATION: AtomicBool = AtomicBool::new(false);

/// Test-only: revoke keyboard ownership before the next wait completion.
static REVOKE_KEY_OWNER_ON_WAKE: AtomicBool = AtomicBool::new(false);

/// Test-only: task that sleeps during `SYS_YIELD`, or zero for any task.
static SLEEP_TEST_TASK: AtomicU64 = AtomicU64::new(0);

/// Test-only: tick count for a yield-sleep, or zero when disabled.
static SLEEP_TEST_TICKS: AtomicU64 = AtomicU64::new(0);

/// True while the test-only blocking keyboard reader path is active.
static BLOCKING_TEST_ACTIVE: AtomicBool = AtomicBool::new(false);

/// True after the test-only survivor made progress while the reader blocked.
static BLOCKING_SURVIVOR_PROGRESS: AtomicBool = AtomicBool::new(false);

/// Test-only: queue one synthetic keyboard event from the survivor's yield.
static SYNTHETIC_KEY_WAKE: AtomicBool = AtomicBool::new(false);

/// Test-only: tick deadline for the manual-boot blocking-input fallback.
static BLOCKING_FALLBACK_DEADLINE: AtomicU64 = AtomicU64::new(0);

/// Test-only: true when the blocking-input timeout fallback woke the reader.
static BLOCKING_FALLBACK_USED: AtomicBool = AtomicBool::new(false);

/// Test-only: observe and cancel a waiting descendant during cleanup.
static CLEANUP_WAIT_TEST_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Test-only: grant keyboard ownership to the spawned cleanup-test child.
static CLEANUP_BLOCKED_TEST_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Test-only: cleanup reaped a descendant that was still waiting or sleeping.
static CLEANUP_WAIT_OBSERVED: AtomicBool = AtomicBool::new(false);

/// Test-only: the cleaned slot and wait were cleared before slot reuse.
static CLEANUP_WAIT_CLEARED: AtomicBool = AtomicBool::new(false);

/// Test-only: a late timer expiry did not wake the cleaned task slot.
static CLEANUP_STALE_WAKE_REJECTED: AtomicBool = AtomicBool::new(false);

/// Test-only: corrupt the saved frame when waking a blocked keyboard task.
static CORRUPT_BLOCKED_FRAME: AtomicBool = AtomicBool::new(false);

/// Test-only: records that the current saved-frame rejection came from the
/// blocked-frame corruption hook rather than the yield corruption test.
static BLOCKED_FRAME_WAS_CORRUPTED: AtomicBool = AtomicBool::new(false);

/// Test-only observation: a keyboard copy fault kept the event queued.
static KEY_EVENT_PRESERVED: AtomicBool = AtomicBool::new(false);

/// Test-only observation: a blocked keyboard wait delivered one event.
static KEY_EVENT_DELIVERED: AtomicBool = AtomicBool::new(false);

/// Test-only observation: yields before a sleeping task woke.
static SLEEP_WAKE_YIELDS: AtomicU64 = AtomicU64::new(0);

/// Number of entries into the dedicated idle loop during boot tests.
static IDLE_ENTRIES: AtomicU64 = AtomicU64::new(0);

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
    /// What this task is blocked or sleeping for.
    wait: WaitDescriptor,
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
    wait: WaitDescriptor::None,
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

    .global nova_run_idle
    nova_run_idle:
        mov rsp, rdi
        xor rbp, rbp
        cld
        call nova_idle_loop
        ud2
"#
);

unsafe extern "C" {
    fn nova_resume_user_frame(frame: *const u64) -> !;
    fn nova_run_idle(stack_top: u64) -> !;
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

/// Restores the saved kernel page tables when a user root may be active.
fn restore_kernel_root() {
    let kernel_cr3 = KERNEL_CR3.load(Ordering::SeqCst);

    if kernel_cr3 != 0 {
        // Safety: the value was the active kernel root before the first user
        // switch and the CPU is leaving or has left every user address space.
        unsafe {
            process::restore(kernel_cr3);
        }
    }
}

/// Returns true when at least one blocked or sleeping task still waits.
fn scheduler_has_waiting_tasks() -> bool {
    // Safety: the scheduler is static and single-core.
    unsafe { (*scheduler()).has_waiting_tasks() }
}

/// Selects one ready task while entering from the idle loop.
fn select_ready_from_idle() -> Option<TaskId> {
    // Safety: the scheduler is static, interrupts are disabled and the idle
    // loop owns scheduler mutation.
    unsafe { (*scheduler()).select_ready() }
}

/// Enters the dedicated idle stack with the kernel root active.
fn enter_idle() -> ! {
    IDLE_ENTRIES.fetch_add(1, Ordering::SeqCst);
    IDLE_ACTIVE.store(true, Ordering::SeqCst);
    let stack_top = unsafe {
        core::ptr::addr_of_mut!(IDLE_STACK.0).cast::<u8>() as u64 + IDLE_STACK_SIZE as u64
    };

    // Safety: interrupts are disabled, the kernel root is active, the FPU is
    // reset and the idle stack is reserved static storage.
    unsafe { nova_run_idle(stack_top) }
}

/// Dedicated idle kernel loop.
///
/// Scheduler state is inspected with IF clear. The single contiguous
/// `sti; hlt; cli` sequence is the only place kernel code enables interrupts;
/// no Rust code runs between the halt return and `cli`.
#[unsafe(no_mangle)]
pub extern "C" fn nova_idle_loop() -> ! {
    loop {
        if let Some(next) = select_ready_from_idle() {
            IDLE_ACTIVE.store(false, Ordering::SeqCst);
            resume_slot(next);
        }

        if !scheduler_has_waiting_tasks() {
            IDLE_ACTIVE.store(false, Ordering::SeqCst);
            finish_to_boot_normal();
        }

        // Safety: IF is clear, the idle stack is live and `sti; hlt; cli` is
        // one contiguous assembly block. It acts as a compiler barrier.
        unsafe {
            core::arch::asm!("sti; hlt; cli", options(nostack));
        }
    }
}

/// Selects the next ready user task, enters idle, or returns to boot.
fn schedule_next_or_idle() -> ! {
    restore_kernel_root();
    CURRENT_TASK.store(0, Ordering::SeqCst);
    crate::process::set_active_pid(0);

    // Safety: the scheduler is static and single-core.
    let next = unsafe { (*scheduler()).select_ready() };

    if let Some(task_id) = next {
        resume_slot(task_id);
    }

    if scheduler_has_waiting_tasks() {
        // Safety: interrupts are disabled, the kernel root is active and no
        // user FPU state may leak into the idle context.
        unsafe {
            fpu::reset_current();
        }

        enter_idle();
    }

    finish_to_boot_normal();
}

/// Resets CPU state and switches from the abandoned kernel stack to boot.
fn return_to_boot_context() -> ! {
    IDLE_ACTIVE.store(false, Ordering::SeqCst);
    ACTIVE.store(false, Ordering::SeqCst);
    CURRENT_TASK.store(0, Ordering::SeqCst);
    crate::process::set_active_pid(0);

    // Safety: interrupts are disabled and the FPU was initialized before any
    // user task ran. The boot context must not inherit a user FPU state.
    unsafe {
        fpu::reset_current();
        core::arch::asm!("cli", options(nomem, nostack));
        context::switch(
            core::ptr::addr_of_mut!(SCRATCH_CONTEXT),
            core::ptr::addr_of!(RETURN_CONTEXT),
        );
    }

    loop {
        core::hint::spin_loop();
    }
}

/// Returns to boot when no ready, running, blocked or sleeping task remains.
///
/// Finished/exited/faulted process records stay in the lifecycle table so the
/// boot test can inspect them and destroy them through the normal retryable
/// cleanup path.
fn finish_to_boot_normal() -> ! {
    restore_kernel_root();

    for index in 1..MAX_TASKS {
        let task_id = index as TaskId;
        let (used, state, pid) = unsafe {
            let slot = &(*slots())[index];
            (slot.used, task_state(&*scheduler(), task_id), slot.pid)
        };

        if pid != 0 {
            release_process_capabilities(pid);
        }

        if (used || state != TaskState::Empty) && !discard_task_slot(task_id) {
            unsafe {
                crate::serial::write_line("[SCHED] Failed to release a finished task slot.");
            }
        }
    }

    return_to_boot_context()
}

/// Quiesces every remaining task and process before returning to boot.
fn finish_to_boot_abort(reason: &'static str) -> ! {
    restore_kernel_root();

    let active_pid = crate::process::active_pid();

    if active_pid != 0 {
        let _ = crate::process::record_fault(13, 0, 0, 0);
    }

    // Repeated passes handle parent/child destroy ordering and retry failed
    // address-space releases. Stop when no live record remains or no progress
    // is possible.
    for _pass in 0..(crate::process::MAX_PROCESSES * 3 + 2) {
        for index in 1..MAX_TASKS {
            let task_id = index as TaskId;
            let (used, state, pid) = unsafe {
                let slot = &(*slots())[index];
                (slot.used, task_state(&*scheduler(), task_id), slot.pid)
            };

            if pid != 0 {
                release_process_capabilities(pid);
            }

            if used || state != TaskState::Empty {
                let _ = discard_task_slot(task_id);
            }
        }

        let snapshot = crate::process::process_snapshot();
        let count = snapshot.count as usize;
        let mut live = 0usize;
        let mut progressed = false;

        for record in snapshot.records.iter().take(count) {
            if record.pid == 0 {
                continue;
            }

            live += 1;
            release_process_capabilities(record.pid);

            if crate::process::state(record.pid) == crate::process::ProcessState::Running {
                if record.pid == crate::process::active_pid() {
                    let _ = crate::process::record_fault(13, 0, 0, 0);
                } else {
                    let _ = crate::process::terminate_orphan(record.pid);
                }
            }

            if record.task_id != 0 {
                let _ = crate::process::detach_task(record.pid);
            }

            if crate::process::destroy_for_cleanup(record.pid).is_ok() {
                progressed = true;
            }
        }

        if live == 0 || !progressed {
            break;
        }
    }

    let _ = release_all_task_slots();
    let live = crate::process::live_count();
    let pending = !crate::process::retry_pending_cleanups();
    let slots_remaining = unsafe {
        (&(*slots()))[1..].iter().any(|slot| slot.used) || (*scheduler()).task_count() != 0
    };

    if live != 0 || pending || slots_remaining {
        unsafe {
            crate::serial::write_string("[SCHED] Abort cleanup incomplete: live=");
            crate::write_number(live as u64);
            crate::serial::write_string(", slots=");
            crate::write_number(if slots_remaining { 1 } else { 0 });
            crate::serial::write_string(", pending=");
            crate::write_number(if pending { 1 } else { 0 });
            crate::serial::write_string(", reason=");
            crate::serial::write_line(reason);
        }
    }

    // Safety: the boot path owns both statics again and returns to boot with
    // no stale task that a later interrupt could wake.
    unsafe {
        scheduler().write(Scheduler::new());
        let array = &mut *slots();
        array.fill(EMPTY_SLOT);
    }

    return_to_boot_context()
}

/// Reports an internal failure and quiesces all remaining state.
fn abort(reason: &'static str) -> ! {
    unsafe {
        crate::serial::write_string("[SCHED] Concurrent user failure: ");
        crate::serial::write_line(reason);
    }

    finish_to_boot_abort(reason)
}

/// Rejects an inconsistent task slot without entering its address space.
///
/// The scheduler never resumes a slot whose process record and saved root do
/// not agree. A still-running record is faulted through the normal containment
/// path; any other inconsistent record is removed from the scheduler and left
/// for its parent or boot cleanup. The remaining ready task, if any, runs next.
/// Cleans live process records that still reference one inconsistent task.
///
/// A live record must not keep a task identifier after containment has
/// released the scheduler slot. Running records are marked exited through the
/// same descendant path, then every owner is destroyed through the retryable
/// cleanup route. Returning false tells the caller to abort and quiesce the
/// entire kernel state instead of leaving an orphaned record.
fn cleanup_task_owners(task_id: TaskId, exclude_pid: u64) -> bool {
    let mut owners = [0u64; crate::process::MAX_PROCESSES];
    let count = crate::process::task_owners(task_id, &mut owners);

    for &owner_pid in &owners[..count] {
        if owner_pid == 0 || owner_pid == exclude_pid {
            continue;
        }

        release_process_capabilities(owner_pid);

        if crate::process::state(owner_pid) == crate::process::ProcessState::Running
            && !crate::process::terminate_orphan(owner_pid)
        {
            return false;
        }

        if !destroy_finished_child(owner_pid) {
            return false;
        }
    }

    true
}

fn quarantine_task_slot(task_id: TaskId, reason: &'static str) -> ! {
    unsafe {
        crate::serial::write_string("[SCHED] Concurrent user slot rejected: ");
        crate::serial::write_line(reason);
    }

    restore_kernel_root();

    let index = usize::from(task_id);

    if index == 0 || index >= MAX_TASKS {
        abort("task identifier out of range");
    }

    let (used, pid) = unsafe {
        let slot = &(*slots())[index];
        (slot.used, slot.pid)
    };

    if !used || pid == 0 {
        CURRENT_TASK.store(0, Ordering::SeqCst);
        crate::process::set_active_pid(0);

        if !cleanup_task_owners(task_id, 0) {
            abort("an inconsistent task slot left an un-cleanable process owner");
        }

        if !discard_task_slot(task_id) {
            abort("the inconsistent task slot could not be released");
        }

        schedule_next_or_idle();
    }

    if crate::process::state(pid) == crate::process::ProcessState::Running {
        CURRENT_TASK.store(u64::from(task_id), Ordering::SeqCst);
        crate::process::set_active_pid(pid);
        fault_current(13, 0, 0, 0);
    }

    release_process_capabilities(pid);

    if !discard_task_slot(task_id) {
        abort("the inconsistent task slot could not be released");
    }

    if crate::process::detach_task(pid).is_err() {
        unsafe {
            crate::serial::write_line("[SCHED] Failed to detach an inconsistent process task.");
        }
    }

    if !cleanup_task_owners(task_id, pid) {
        abort("an inconsistent task slot left an un-cleanable process owner");
    }

    schedule_next_or_idle()
}

/// Result of completing a wait descriptor before resuming a task.
enum WaitResumeAction {
    /// Continue into the saved ring-3 frame.
    Continue,
    /// Keep the wait and park the task again.
    ReBlock(WaitDescriptor),
    /// The process or address space is inconsistent; contain the task.
    Quarantine(&'static str),
}

/// Completes one wait in scheduler/resume context before entering ring 3.
///
/// The CPU is at CPL0 with interrupts disabled. Keyboard copies happen here,
/// never in the keyboard interrupt handler; user memory is reached through the
/// owning address space and HHDM page walk.
fn complete_wait_on_resume(task_id: TaskId, pid: u64, root: u64) -> WaitResumeAction {
    let index = usize::from(task_id);
    // Safety: the slot array is static and interrupts are disabled.
    let wait = unsafe { (*slots())[index].wait };

    match wait {
        WaitDescriptor::None => WaitResumeAction::Continue,
        WaitDescriptor::Timed { deadline } => {
            // Safety: the scheduler is static and single-core.
            let now = unsafe { (*scheduler()).now() };

            if now >= deadline {
                if SLEEP_TEST_TICKS.load(Ordering::SeqCst) != 0 {
                    SLEEP_WAKE_YIELDS.store(YIELD_COUNT.load(Ordering::SeqCst), Ordering::SeqCst);
                }
                unsafe {
                    (*slots())[index].wait = WaitDescriptor::None;
                }
                WaitResumeAction::Continue
            } else {
                WaitResumeAction::ReBlock(wait)
            }
        }
        WaitDescriptor::ChildExit { child_pid } => {
            match crate::process::wait_status(pid, child_pid) {
                Ok(Some(status)) => {
                    restore_kernel_root();
                    let reaped = destroy_finished_child(child_pid);
                    let result = if reaped { status } else { ERROR_STATE };

                    unsafe {
                        let slot = &mut (*slots())[index];
                        slot.wait = WaitDescriptor::None;
                        slot.frame[FRAME_RAX] = result;
                    }
                    WaitResumeAction::Continue
                }
                Ok(None) => WaitResumeAction::ReBlock(wait),
                Err(crate::process::ProcessError::NotAChild) => {
                    unsafe {
                        let slot = &mut (*slots())[index];
                        slot.wait = WaitDescriptor::None;
                        slot.frame[FRAME_RAX] = ERROR_PERMISSION;
                    }
                    WaitResumeAction::Continue
                }
                Err(crate::process::ProcessError::MissingProcess) => {
                    unsafe {
                        let slot = &mut (*slots())[index];
                        slot.wait = WaitDescriptor::None;
                        slot.frame[FRAME_RAX] = ERROR_ARGUMENT;
                    }
                    WaitResumeAction::Continue
                }
                Err(_) => {
                    unsafe {
                        let slot = &mut (*slots())[index];
                        slot.wait = WaitDescriptor::None;
                        slot.frame[FRAME_RAX] = ERROR_STATE;
                    }
                    WaitResumeAction::Continue
                }
            }
        }
        WaitDescriptor::KeyboardInput { address } => {
            let mut target = address;

            if CORRUPT_KEY_DESTINATION.swap(false, Ordering::SeqCst) {
                target = USER_ADDRESS_LIMIT;
            }

            let owner_matches = if REVOKE_KEY_OWNER_ON_WAKE.swap(false, Ordering::SeqCst) {
                let _ = crate::drivers::keyboard::release_input_owner(pid);
                false
            } else {
                crate::drivers::keyboard::input_owner() == pid
            };
            let process_running =
                crate::process::state(pid) == crate::process::ProcessState::Running;
            let space = crate::process::space(pid);
            let space_valid = space.is_some_and(|space| space.root() == root);
            let range_valid = owner_matches
                && process_running
                && space_valid
                && space.is_some_and(|space| {
                    space
                        .validate_user_range(target, KEY_EVENT_BYTES, true)
                        .is_ok()
                });
            let event = if owner_matches && process_running && space_valid && range_valid {
                crate::drivers::keyboard::peek_service_event_for(pid)
            } else {
                None
            };
            let mut copy_ok = false;

            if let (Some(space), Some(event)) = (space, event) {
                let record = KeyEventRecord {
                    code: event.code,
                    pressed: if event.pressed { 1 } else { 0 },
                    modifiers: event.modifiers,
                    reserved: 0,
                };
                let bytes = record_bytes(&record);
                copy_ok = space.copy_to_user(target, &bytes).is_ok();
            }

            let decision = keyboard_completion_decision(
                owner_matches,
                process_running,
                space_valid,
                range_valid,
                event.is_some(),
                copy_ok,
            );

            if !matches!(decision, KeyboardWaitDecision::ReBlock) {
                BLOCKING_FALLBACK_DEADLINE.store(0, Ordering::SeqCst);
            }

            match decision {
                KeyboardWaitDecision::Complete => {
                    let popped = crate::drivers::keyboard::pop_service_event_for(pid).is_some();
                    let delivered = popped && owner_matches;
                    if delivered {
                        KEY_EVENT_DELIVERED.store(true, Ordering::SeqCst);
                        if BLOCKING_TEST_ACTIVE.load(Ordering::SeqCst) {
                            unsafe {
                                crate::serial::write_line(
                                    "[SCHED] Blocking reader event delivered.",
                                );
                            }
                        }
                    }
                    unsafe {
                        let slot = &mut (*slots())[index];
                        slot.wait = WaitDescriptor::None;
                        slot.frame[FRAME_RAX] = if popped { KEY_EVENT_BYTES } else { ERROR_STATE };
                    }
                    WaitResumeAction::Continue
                }
                KeyboardWaitDecision::FaultKeepEvent => {
                    if crate::drivers::keyboard::peek_service_event_for(pid).is_some() {
                        KEY_EVENT_PRESERVED.store(true, Ordering::SeqCst);
                        unsafe {
                            crate::serial::write_line(
                                "[SCHED] Keyboard copy fault preserved event.",
                            );
                        }
                    }
                    unsafe {
                        let slot = &mut (*slots())[index];
                        slot.wait = WaitDescriptor::None;
                        slot.frame[FRAME_RAX] = ERROR_FAULT;
                    }
                    WaitResumeAction::Continue
                }
                KeyboardWaitDecision::Permission => {
                    unsafe {
                        let slot = &mut (*slots())[index];
                        slot.wait = WaitDescriptor::None;
                        slot.frame[FRAME_RAX] = ERROR_PERMISSION;
                    }
                    WaitResumeAction::Continue
                }
                KeyboardWaitDecision::ReBlock => WaitResumeAction::ReBlock(wait),
                KeyboardWaitDecision::State => WaitResumeAction::Quarantine(
                    "keyboard wait process or address space state is invalid",
                ),
            }
        }
        WaitDescriptor::IpcSend { .. }
        | WaitDescriptor::IpcCall { .. }
        | WaitDescriptor::IpcReceive { .. }
        | WaitDescriptor::IpcReply { .. } => match crate::ipc::resume_wait(pid, wait) {
            crate::ipc::IpcWaitDecision::Complete(result) => {
                unsafe {
                    let slot = &mut (*slots())[index];
                    slot.wait = WaitDescriptor::None;
                    slot.frame[FRAME_RAX] = result;
                }
                WaitResumeAction::Continue
            }
            crate::ipc::IpcWaitDecision::ReBlock(next) => WaitResumeAction::ReBlock(next),
            crate::ipc::IpcWaitDecision::Quarantine => {
                WaitResumeAction::Quarantine("IPC wait state is inconsistent")
            }
        },
    }
}

/// Parks the selected task again when a wait cannot complete yet.
fn park_current_for_wait(task_id: TaskId, wait: WaitDescriptor) -> ! {
    let index = usize::from(task_id);
    // Safety: the scheduler is static and single-core; the task is Running.
    let parked = unsafe {
        let schedule = &mut *scheduler();

        match wait {
            WaitDescriptor::Timed { deadline } => schedule.sleep(task_id, deadline),
            WaitDescriptor::IpcSend { deadline, .. }
            | WaitDescriptor::IpcCall { deadline, .. }
            | WaitDescriptor::IpcReceive { deadline, .. }
            | WaitDescriptor::IpcReply { deadline, .. }
                if deadline != 0 =>
            {
                schedule.sleep(task_id, deadline)
            }
            _ => schedule.block(task_id),
        }
    };

    if parked.is_err() {
        unsafe {
            (*slots())[index].wait = WaitDescriptor::None;
        }
        abort("failed to park a task for a pending wait");
    }

    CURRENT_TASK.store(0, Ordering::SeqCst);
    crate::process::set_active_pid(0);
    restore_kernel_root();
    schedule_next_or_idle()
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

    // Safety: the scheduler is static and single-core.
    let (selected, schedule_current) = unsafe {
        let schedule = &*scheduler();
        (task_state(schedule, task_id), schedule.current())
    };

    if selected != TaskState::Running || schedule_current != Some(task_id) {
        quarantine_task_slot(task_id, "task scheduler state does not match selection");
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
    let saved_rip = unsafe { (*slot_pointer).frame[FRAME_RIP] };

    if invalid_frame {
        let blocked_corruption = BLOCKED_FRAME_WAS_CORRUPTED.swap(false, Ordering::SeqCst);
        unsafe {
            if blocked_corruption {
                crate::serial::write_line("[SCHED] Blocked saved frame rejected before resume.");
            } else {
                crate::serial::write_line("[SCHED] Saved slot frame rejected before resume.");
            }
        }

        restore_kernel_root();
        fault_current(13, 0, saved_rip, 0);
    }

    let invalid_fpu = unsafe { (*slot_pointer).fpu.validate_mxcsr().is_err() };

    if invalid_fpu {
        unsafe {
            crate::serial::write_line("[SCHED] Saved slot FPU state rejected before resume.");
        }

        restore_kernel_root();
        fault_current(13, 0, saved_rip, 0);
    }

    match complete_wait_on_resume(task_id, pid, root) {
        WaitResumeAction::Continue => {}
        WaitResumeAction::ReBlock(wait) => park_current_for_wait(task_id, wait),
        WaitResumeAction::Quarantine(reason) => quarantine_task_slot(task_id, reason),
    }

    // Safety: the loader verified the user root and the kernel mappings are
    // shared. Interrupts are disabled.
    let previous = unsafe { process::enter(root) };

    if KERNEL_CR3.load(Ordering::SeqCst) == 0 {
        KERNEL_CR3.store(previous, Ordering::SeqCst);
    }

    // Safety: interrupts are disabled, the FPU is initialized and the slot's
    // state was produced by FXSAVE or FxSaveArea::default_state. The frame and
    // MXCSR were validated above and the FPU wrapper declares XMM clobbers.
    unsafe {
        let slot = &*slot_pointer;
        fpu::restore(&slot.fpu);
        nova_resume_user_frame(slot.frame.as_ptr())
    }
}

/// Action chosen by the timer path before EOI and task switch.
pub enum TimerDecision {
    /// Resume the interrupted task or return to idle.
    Stay,
    /// Switch to another ready user task after EOI.
    Switch(TaskId),
    /// Contain an invalid live user frame as a task fault.
    FaultCurrent {
        /// Saved instruction pointer for diagnostics.
        rip: u64,
    },
    /// Reject the current slot without trusting the scheduler/CPU mapping.
    RejectCurrent {
        /// Current task identifier when it is a valid table index.
        task_id: Option<TaskId>,
        /// Short reason for the containment log.
        reason: &'static str,
    },
    /// Fatal scheduler invariant failure without mutating scheduler state.
    Abort(&'static str),
}

/// Validates and saves the interrupted frame before committing a switch.
///
/// Called from the timer interrupt with IF clear. No scheduler state changes
/// on a failed validation. EOI is sent by the caller after this function
/// returns and before any switch or cleanup action.
pub fn prepare_timer_tick(frame: u64) -> TimerDecision {
    if frame == 0 {
        return TimerDecision::Abort("timer interrupt frame pointer is missing");
    }

    // Safety: FRAME_CS lies in every interrupt frame (ring 0 or ring 3).
    let saved_cs = unsafe { core::ptr::read_volatile((frame as *const u64).add(FRAME_CS)) };
    let privilege = saved_cs & 3;

    if privilege == 3 {
        let current_value = CURRENT_TASK.load(Ordering::SeqCst);

        if current_value == 0 || current_value as usize >= MAX_TASKS {
            return TimerDecision::Abort("timer tick without a current user task");
        }

        let current = current_value as TaskId;

        if current == 0 {
            return TimerDecision::Abort("timer tick selected the reserved idle task");
        }

        let index = usize::from(current);
        let (used, slot_pid, slot_root) = unsafe {
            let slot = &(*slots())[index];
            (slot.used, slot.pid, slot.root)
        };
        // Safety: the scheduler is static and single-core.
        let (state, selected) = unsafe {
            let schedule = &*scheduler();
            (task_state(schedule, current), schedule.current())
        };

        if !used
            || slot_pid == 0
            || slot_root == 0
            || state != TaskState::Running
            || selected != Some(current)
        {
            return TimerDecision::RejectCurrent {
                task_id: Some(current),
                reason: "current user task slot is inconsistent",
            };
        }

        if crate::process::state(slot_pid) != crate::process::ProcessState::Running
            || crate::process::space(slot_pid).map(|space| space.root()) != Some(slot_root)
        {
            return TimerDecision::RejectCurrent {
                task_id: Some(current),
                reason: "current user process state does not match the slot",
            };
        }

        // Safety: CS has RPL 3, so the CPU pushed the five-word privilege frame.
        let saved_ss = unsafe { core::ptr::read_volatile((frame as *const u64).add(FRAME_SS)) };
        let saved_rip = unsafe { core::ptr::read_volatile((frame as *const u64).add(FRAME_RIP)) };
        let saved_rsp = unsafe { core::ptr::read_volatile((frame as *const u64).add(FRAME_RSP)) };
        let expected_cs = u64::from(USER_CODE_SELECTOR | 3);
        let expected_ss = u64::from(USER_DATA_SELECTOR | 3);

        if saved_cs != expected_cs
            || saved_ss != expected_ss
            || saved_rip >= USER_ADDRESS_LIMIT
            || saved_rsp >= USER_ADDRESS_LIMIT
        {
            return TimerDecision::FaultCurrent { rip: saved_rip };
        }

        // Normalize the live frame before it can return through iretq.
        unsafe {
            let flags_pointer = (frame as *mut u64).add(FRAME_RFLAGS);
            let flags = core::ptr::read_volatile(flags_pointer);
            core::ptr::write_volatile(flags_pointer, sanitize_user_rflags(flags));
        }

        // Save the outgoing task state before any scheduler mutation.
        unsafe {
            let slot = &mut (*slots())[index];
            fpu::save(&mut slot.fpu);
        }
        save_frame(current, frame);

        // Safety: the scheduler is static and single-core; the frame and slot
        // were validated and saved above.
        let now = unsafe {
            let schedule = &mut *scheduler();
            let now = schedule.advance_time();
            let _ = schedule.expire_sleepers(now);
            now
        };
        maybe_complete_blocking_timeout(now);

        // Safety: the scheduler is static and single-core.
        let next = unsafe { (*scheduler()).rotate() };

        let Some(next) = next else {
            return TimerDecision::Abort("no runnable task after timer preemption");
        };

        if next == current {
            TimerDecision::Stay
        } else {
            TimerDecision::Switch(next)
        }
    } else if privilege == 0 {
        if !IDLE_ACTIVE.load(Ordering::SeqCst) {
            return TimerDecision::Abort("timer interrupt in non-idle kernel context");
        }

        // Safety: the scheduler is static and single-core.
        let now = unsafe {
            let schedule = &mut *scheduler();
            let now = schedule.advance_time();
            let _ = schedule.expire_sleepers(now);
            now
        };
        maybe_complete_blocking_timeout(now);
        TimerDecision::Stay
    } else {
        TimerDecision::Abort("timer interrupt from an invalid privilege level")
    }
}

/// Applies the timer decision after EOI has been sent.
pub fn finish_timer_tick(decision: TimerDecision) {
    match decision {
        TimerDecision::Stay => {}
        TimerDecision::Switch(task_id) => {
            USER_PREEMPTIONS.fetch_add(1, Ordering::SeqCst);
            resume_slot(task_id);
        }
        TimerDecision::FaultCurrent { rip } => {
            restore_kernel_root();
            fault_current(13, 0, rip, 0);
        }
        TimerDecision::RejectCurrent {
            task_id: Some(task_id),
            reason,
        } => quarantine_task_slot(task_id, reason),
        TimerDecision::RejectCurrent {
            task_id: None,
            reason,
        }
        | TimerDecision::Abort(reason) => abort(reason),
    }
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
    schedule_next_or_idle()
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
    schedule_next_or_idle()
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

    // Clear the process handle table first, then cancel every IPC operation
    // tied to this process. Both operations are idempotent so cleanup retries
    // cannot double-release state.
    let _ = crate::capability::release_process(pid);
    crate::ipc::release_process(pid);

    let _ = crate::display_service::release_owner(pid);
    let _ = crate::drivers::keyboard::release_input_owner(pid);
    let _ = crate::drivers::mouse::release_input_owner(pid);

    // Safety: the slot array is static and interrupts are disabled on every
    // cleanup path.
    unsafe {
        let array = &mut *slots();

        for slot in &mut array[1..] {
            if slot.used && slot.pid == pid {
                slot.wait = WaitDescriptor::None;
            }
        }
    }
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

    // Safety: the slot array and scheduler are static and single-core.
    unsafe {
        let slot = &(*slots())[index];
        let schedule = &*scheduler();

        if slot.used
            && slot.pid == parent_pid
            && slot.wait.matches_child(child_pid)
            && task_state(schedule, parent_task) == TaskState::Blocked
        {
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
        (*slots())[index].wait = WaitDescriptor::None;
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

    let index = usize::from(task_id);

    if index == 0 || index >= MAX_TASKS {
        return false;
    }

    let (used, slot_pid) = unsafe {
        let slot = &(*slots())[index];
        (slot.used, slot.pid)
    };

    if used && slot_pid != pid {
        unsafe {
            crate::serial::write_line("[SCHED] Cleanup task slot PID mismatch.");
        }
        return false;
    }

    release_process_capabilities(pid);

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
        let mut cleanup_task = 0usize;
        let mut cleanup_observed_wait = false;
        let mut cleanup_wait_blocked = false;

        if CLEANUP_WAIT_TEST_ACTIVE.load(Ordering::SeqCst)
            && let Some(task_id) = crate::process::task_id(child_pid)
        {
            let index = usize::from(task_id);

            if index > 0 && index < MAX_TASKS {
                // Safety: the scheduler and slots are static and single-core;
                // interrupts are disabled on the parent-exit cleanup path.
                unsafe {
                    let schedule = &*scheduler();
                    let slot = &(*slots())[index];
                    let state = task_state(schedule, task_id);
                    let wait = slot.wait;
                    let waiting = matches!(state, TaskState::Blocked | TaskState::Sleeping)
                        && !matches!(wait, WaitDescriptor::None);

                    if slot.used && slot.pid == child_pid && waiting {
                        cleanup_task = index;
                        cleanup_observed_wait = true;
                        cleanup_wait_blocked = matches!(wait, WaitDescriptor::KeyboardInput { .. });
                    }
                }
            }
        }

        if cleanup_observed_wait && !CLEANUP_WAIT_OBSERVED.swap(true, Ordering::SeqCst) {
            unsafe {
                crate::serial::write_line(if cleanup_wait_blocked {
                    "[SCHED] Cleanup canceled blocked wait."
                } else {
                    "[SCHED] Cleanup canceled sleeping wait."
                });
            }
        }

        release_process_capabilities(child_pid);

        if !crate::process::terminate_orphan(child_pid) {
            failed += 1;
            continue;
        }

        if !destroy_finished_child(child_pid) {
            failed += 1;
            continue;
        }

        if cleanup_observed_wait && cleanup_task > 0 {
            if cleanup_wait_blocked {
                // A late keyboard wake for the canceled PID must find no
                // matching slot after the wait and slot were cleared.
                notify_keyboard_event(child_pid);
            }

            // Safety: the cleaned slot must now be absent; simulate a much
            // later timer expiry to prove a stale wake cannot re-enter it.
            let stale_rejected = unsafe {
                let schedule = &mut *scheduler();
                let now = schedule.now();
                let _ = schedule.expire_sleepers(now.saturating_add(10_000));
                let slot = &(*slots())[cleanup_task];

                !slot.used
                    && matches!(slot.wait, WaitDescriptor::None)
                    && task_state(schedule, cleanup_task as TaskId) == TaskState::Empty
            };

            if stale_rejected {
                CLEANUP_WAIT_CLEARED.store(true, Ordering::SeqCst);
                CLEANUP_STALE_WAKE_REJECTED.store(true, Ordering::SeqCst);
            }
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

    restore_kernel_root();

    let reaped = destroy_finished_child(child_pid);

    if !reaped {
        unsafe {
            crate::serial::write_line("[PROCESS] Wait reap failed.");
        }
    }

    let index = usize::from(parent_task);

    if index >= MAX_TASKS {
        abort("waiting parent task identifier out of range");
    }

    // Safety: the parent slot is static and the parent is blocked. The return
    // slot is the saved rax word of its wait syscall frame.
    let woke = unsafe {
        let slot = &mut (*slots())[index];

        if !slot.used || !slot.wait.matches_child(child_pid) {
            false
        } else {
            slot.wait = WaitDescriptor::None;
            slot.frame[FRAME_RAX] = if reaped { status } else { ERROR_STATE };
            (*scheduler()).wake(parent_task).is_ok()
        }
    };

    if !woke {
        abort("waking a parent with ready wait status failed");
    }
}

/// Creates and registers one child process from a user-supplied ELF image.
pub fn spawn(image: &[u8], parent_pid: u64) -> Result<u64, SpawnError> {
    spawn_inner(
        image,
        parent_pid,
        true,
        false,
        crate::arch::x86_64::process::USER_STACK_PAGES,
    )
}

/// Creates one signed-container application with a parent-derived principal.
///
/// Signed containers are ordinary applications launched by a caller, not
/// kernel-started services: the child inherits a bound user parent or stays
/// unauthenticated, and never gains a `System` principal from verification.
pub fn spawn_app(image: &[u8], parent_pid: u64) -> Result<u64, SpawnError> {
    spawn_app_with_stack(
        image,
        parent_pid,
        crate::arch::x86_64::process::USER_STACK_PAGES,
    )
}

/// Creates one signed-container application with an explicit user stack size.
///
/// The principal rule is identical to [`spawn_app`]: the child inherits a
/// bound user parent or stays unauthenticated and never gains `System`.
pub fn spawn_app_with_stack(
    image: &[u8],
    parent_pid: u64,
    stack_pages: usize,
) -> Result<u64, SpawnError> {
    spawn_inner(image, parent_pid, false, false, stack_pages)
}

/// Creates and registers one kernel-registered trusted service process.
///
/// Service starts use the same validated process loader and lifecycle, but do
/// not increment the user SYS_SPAWN test counter or emit the user spawn marker.
pub fn spawn_service(image: &[u8], parent_pid: u64) -> Result<u64, SpawnError> {
    spawn_service_with_stack(
        image,
        parent_pid,
        crate::arch::x86_64::process::USER_STACK_PAGES,
    )
}

/// Creates one trusted service process with an explicit user stack size.
///
/// The extra stack frames are part of the service's kernel-accounted address
/// space and are released by the normal process teardown path.
pub fn spawn_service_with_stack(
    image: &[u8],
    parent_pid: u64,
    stack_pages: usize,
) -> Result<u64, SpawnError> {
    spawn_inner(image, parent_pid, false, true, stack_pages)
}

/// Shared spawn body for user `SYS_SPAWN` and kernel-registered service starts.
fn spawn_inner(
    image: &[u8],
    parent_pid: u64,
    accounted: bool,
    trusted_system: bool,
    stack_pages: usize,
) -> Result<u64, SpawnError> {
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

    let (handle, loaded) = crate::process::create_child_with_stack_and_trust(
        image,
        parent_pid,
        stack_pages,
        trusted_system,
    )
    .map_err(SpawnError::Process)?;

    // Test-only hook: the blocked-descendant cleanup test grants keyboard
    // ownership to the spawned child so its SYS_KEY_READ enters a real
    // KeyboardInput wait before the parent exits.
    if CLEANUP_BLOCKED_TEST_ACTIVE.load(Ordering::SeqCst)
        && let Err(reason) = crate::drivers::keyboard::set_synthetic_test_input_owner(handle.pid)
    {
        let cleanup = crate::process::destroy_for_cleanup(handle.pid);

        unsafe {
            crate::serial::write_string("[SCHED] Cleanup blocked test owner grant failed: ");
            crate::serial::write_line(reason);
        }

        return match cleanup {
            Ok(()) => Err(SpawnError::Register),
            Err(error) => Err(SpawnError::Process(crate::process::CreateError::Cleanup(
                error,
            ))),
        };
    }

    if let Err(reason) = register_task(task_id, handle.pid, &loaded) {
        let _ = crate::drivers::keyboard::release_input_owner(handle.pid);
        let _ = crate::drivers::mouse::release_input_owner(handle.pid);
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

    if accounted {
        unsafe {
            crate::serial::write_string("[PROCESS] Spawned PID ");
            crate::write_number(handle.pid);
            crate::serial::write_string(" from PID ");
            crate::write_number(parent_pid);
            crate::serial::write_line("");
        }

        SPAWN_COUNT.fetch_add(1, Ordering::SeqCst);
    }

    Ok(handle.pid)
}

/// Returns true when the keyboard owner is blocked on a keyboard wait.
fn synthetic_wake_owner_blocked(owner: u64) -> bool {
    // Safety: the scheduler and slots are static and single-core; interrupts
    // are disabled on the yield path.
    unsafe {
        let schedule = &*scheduler();

        for index in 1..MAX_TASKS {
            let slot = &(*slots())[index];

            if slot.used
                && slot.pid == owner
                && matches!(slot.wait, WaitDescriptor::KeyboardInput { .. })
                && task_state(schedule, index as TaskId) == TaskState::Blocked
            {
                return true;
            }
        }
    }

    false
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

        slot.wait = WaitDescriptor::None;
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

    // Test-only corruption of the just-saved MXCSR value. Resume validation
    // must contain the invalid FPU state as a task fault.
    if CORRUPT_SAVED_MXCSR.swap(false, Ordering::SeqCst) {
        unsafe {
            (*slots())[usize::from(current)].fpu.set_mxcsr(0xffff_0000);
        }
    }

    let sleep_ticks = SLEEP_TEST_TICKS.load(Ordering::SeqCst);
    let sleep_task = SLEEP_TEST_TASK.load(Ordering::SeqCst);

    if sleep_ticks != 0 && (sleep_task == 0 || sleep_task == u64::from(current)) {
        // Safety: the scheduler is static and single-core.
        let deadline = unsafe { (*scheduler()).now().saturating_add(sleep_ticks) };
        block_current(WaitDescriptor::Timed { deadline }, frame);
    }

    if SYNTHETIC_KEY_WAKE.load(Ordering::SeqCst) {
        let owner = crate::drivers::keyboard::input_owner();

        // Queue the synthetic event only after the reader is truly blocked.
        // A timer preemption before its first syscall must not satisfy an
        // immediate read and bypass the blocking completion path.
        if owner != 0
            && synthetic_wake_owner_blocked(owner)
            && SYNTHETIC_KEY_WAKE.swap(false, Ordering::SeqCst)
            && crate::drivers::keyboard::queue_test_event_for(
                owner,
                crate::drivers::keyboard::ServiceEvent {
                    code: 0,
                    pressed: true,
                    modifiers: 0,
                },
            )
        {
            notify_keyboard_event(owner);
        }
    }

    if BLOCKING_TEST_ACTIVE.load(Ordering::SeqCst)
        && !BLOCKING_SURVIVOR_PROGRESS.swap(true, Ordering::SeqCst)
    {
        unsafe {
            crate::serial::write_line("[SCHED] Blocking survivor progress.");
        }
    }

    // Safety: the scheduler is static and single-core; the current task is
    // Running and the saved frame is ready.
    let next = unsafe { (*scheduler()).rotate() };
    let Some(next) = next else {
        abort("yield selected no ready task");
    };

    let index = usize::from(next);

    if index == 0 || index >= MAX_TASKS {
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

    WAIT_COUNT.fetch_add(1, Ordering::SeqCst);
    block_current(WaitDescriptor::ChildExit { child_pid }, frame)
}

/// Destroys a freshly registered service that failed capability setup.
///
/// The task has not run yet. The normal retryable cleanup path releases its
/// scheduler slot, handles and IPC state before destroying the address space.
pub fn terminate_unstarted_service(pid: u64) -> bool {
    crate::process::destroy_for_cleanup(pid).is_ok()
}

/// Reaps one already-finished direct child for nonblocking `SYS_WAIT_TRY`.
///
/// The caller must first check `process::wait_status` for this parent/child
/// pair. Reaping uses the same teardown path as blocking `SYS_WAIT`.
pub fn reap_finished_child(child_pid: u64) -> bool {
    destroy_finished_child(child_pid)
}

/// Reaps one already-finished child and releases any leftover task state.
fn reap_child(child_pid: u64) -> Result<(), WaitError> {
    if destroy_finished_child(child_pid) {
        Ok(())
    } else {
        Err(WaitError::Reap)
    }
}

/// Saves the current user frame and parks the task on one wait descriptor.
fn block_current(wait: WaitDescriptor, frame: *mut u64) -> ! {
    if !active() || frame.is_null() {
        abort("blocking wait without an active user frame");
    }

    let current_value = CURRENT_TASK.load(Ordering::SeqCst);

    if current_value == 0 || current_value as usize >= MAX_TASKS {
        abort("blocking wait without a current task");
    }

    let current = current_value as TaskId;

    if current == 0 {
        abort("blocking wait selected the reserved idle task");
    }

    let index = usize::from(current);
    let (used, pid) = unsafe {
        let slot = &(*slots())[index];
        (slot.used, slot.pid)
    };

    if !used || pid == 0 {
        abort("blocking wait without a live task slot");
    }

    // Safety: the slot is live, interrupts are disabled and the frame is the
    // live syscall frame for this task.
    unsafe {
        let slot = &mut (*slots())[index];
        slot.wait = wait;
        fpu::save(&mut slot.fpu);
    }
    save_frame(current, frame as u64);

    if BLOCKING_TEST_ACTIVE.load(Ordering::SeqCst)
        && matches!(wait, WaitDescriptor::KeyboardInput { .. })
    {
        // Safety: the scheduler is static and single-core; interrupts are off.
        let now = unsafe { (*scheduler()).now() };
        BLOCKING_FALLBACK_DEADLINE.store(
            now.saturating_add(BLOCKING_FALLBACK_TICKS),
            Ordering::SeqCst,
        );

        unsafe {
            crate::serial::write_string("[SCHED] Blocking wait active: PID ");
            crate::write_number(pid);
            crate::serial::write_string(", task ");
            crate::write_number(u64::from(current));
            crate::serial::write_line("");
        }
    }

    // Safety: the scheduler is static and single-core; the current task is
    // Running and its frame/FPU state is saved above.
    let parked = unsafe {
        let schedule = &mut *scheduler();

        match wait {
            WaitDescriptor::Timed { deadline } => schedule.sleep(current, deadline),
            WaitDescriptor::IpcSend { deadline, .. }
            | WaitDescriptor::IpcCall { deadline, .. }
            | WaitDescriptor::IpcReceive { deadline, .. }
            | WaitDescriptor::IpcReply { deadline, .. }
                if deadline != 0 =>
            {
                schedule.sleep(current, deadline)
            }
            _ => schedule.block(current),
        }
    };

    if parked.is_err() {
        unsafe {
            (*slots())[index].wait = WaitDescriptor::None;
        }
        abort("the current task could not enter its wait state");
    }

    CURRENT_TASK.store(0, Ordering::SeqCst);
    crate::process::set_active_pid(0);
    restore_kernel_root();
    schedule_next_or_idle()
}

/// Blocks the current terminal task until a keyboard event is available.
///
/// The caller is the `SYS_KEY_READ` syscall handler with interrupts disabled.
/// The task frame and FPU state are saved, the task becomes `Blocked`, and the
/// scheduler runs another ready task or idle. Completion and the user-memory
/// copy happen later in scheduler/resume context.
pub fn input_wait(frame: *mut u64, pid: u64, address: u64) -> ! {
    if !active() || frame.is_null() {
        abort("keyboard wait without an active user frame");
    }

    if current_pid() != pid {
        abort("keyboard wait PID does not match the current task");
    }

    block_current(WaitDescriptor::KeyboardInput { address }, frame)
}

/// Returns the current monotonic scheduler tick.
pub fn scheduler_now() -> u64 {
    // Safety: the scheduler is static and single-core; interrupts are disabled
    // on every syscall and resume path.
    unsafe { (*scheduler()).now() }
}

/// Blocks the current task on one validated IPC wait.
pub fn ipc_wait(frame: *mut u64, pid: u64, wait: WaitDescriptor) -> ! {
    if !active() || frame.is_null() {
        abort("IPC wait without an active user frame");
    }

    if current_pid() != pid {
        abort("IPC wait PID does not match the current task");
    }

    if !wait.is_ipc() {
        abort("IPC wait received a non-IPC descriptor");
    }

    block_current(wait, frame)
}

/// Finds one live user slot for a process identifier.
fn slot_for_pid(pid: u64) -> Option<usize> {
    if pid == 0 {
        return None;
    }

    // Safety: the slot array is static and single-core.
    unsafe {
        let array = &*slots();
        array[1..]
            .iter()
            .position(|slot| slot.used && slot.pid == pid)
            .map(|position| position + 1)
    }
}

/// Completes one blocked IPC task and wakes it from Blocked or Sleeping.
///
/// Used by message delivery, reply, cancellation and peer-death cleanup. The
/// caller has already copied any user response; this only updates the saved
/// frame and scheduler state.
pub fn ipc_complete_task(pid: u64, result: u64) -> bool {
    if !active() {
        return false;
    }

    let Some(index) = slot_for_pid(pid) else {
        return false;
    };

    let Some(task_id) = crate::process::task_id(pid) else {
        return false;
    };

    if usize::from(task_id) >= MAX_TASKS || task_id == 0 {
        return false;
    }

    // Safety: the slot array and scheduler are static and single-core;
    // interrupts are disabled around IPC delivery.
    unsafe {
        let schedule = &mut *scheduler();
        let state = task_state(schedule, task_id);

        let slot = &mut (*slots())[index];
        if !slot.used || slot.pid != pid {
            return false;
        }

        // A timer expiry can make the waiting task Ready before it resumes.
        // Its wait descriptor and endpoint rendezvous slot are still live, so
        // complete the IPC wait in place instead of hiding the delivery from
        // a task that is about to resume through the timeout path.
        if state == TaskState::Ready && slot.wait.is_ipc() {
            slot.wait = WaitDescriptor::None;
            slot.frame[FRAME_RAX] = result;
            return true;
        }

        if !matches!(state, TaskState::Blocked | TaskState::Sleeping) {
            return false;
        }

        slot.wait = WaitDescriptor::None;
        slot.frame[FRAME_RAX] = result;
        schedule.wake_waiting(task_id).is_ok()
    }
}

/// Changes the wait descriptor of one blocked or sleeping IPC task.
///
/// Used when a delivered call transitions its sender from waiting for delivery
/// to waiting for the one-shot reply. The scheduler state and absolute deadline
/// stay unchanged.
pub fn ipc_transition_wait(pid: u64, wait: WaitDescriptor) -> bool {
    if !active() || !wait.is_ipc() {
        return false;
    }

    let Some(index) = slot_for_pid(pid) else {
        return false;
    };

    let Some(task_id) = crate::process::task_id(pid) else {
        return false;
    };

    if usize::from(task_id) >= MAX_TASKS || task_id == 0 {
        return false;
    }

    // Safety: the slot array and scheduler are static and single-core.
    unsafe {
        let schedule = &*scheduler();
        let state = task_state(schedule, task_id);

        let slot = &mut (*slots())[index];
        if !slot.used || slot.pid != pid {
            return false;
        }

        // A task woken by its timer but not yet resumed still owns the
        // endpoint rendezvous slot. Move it directly to the reply wait; the
        // resume path will enforce the original deadline or consume the reply.
        if state != TaskState::Ready && !matches!(state, TaskState::Blocked | TaskState::Sleeping) {
            return false;
        }
        if !slot.wait.is_ipc() {
            return false;
        }

        slot.wait = wait;
        true
    }
}

/// Serializes one key event record into little-endian bytes.
fn record_bytes(record: &KeyEventRecord) -> [u8; 8] {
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

/// Wakes the exact blocked keyboard owner from the keyboard interrupt.
///
/// Runs with IF clear in the keyboard IRQ; it only changes the matching task
/// from `Blocked` to `Ready`. It must not copy user memory, switch CR3,
/// restore FPU state or resume a task.
pub fn notify_keyboard_event(pid: u64) {
    if !active() || pid == 0 {
        return;
    }

    // Safety: the scheduler and slots are static and single-core; the keyboard
    // interrupt gate clears IF before this function runs.
    unsafe {
        let schedule = &mut *scheduler();

        for index in 1..MAX_TASKS {
            let task_id = index as TaskId;
            let (used, slot_pid, wait) = {
                let slot = &(*slots())[index];
                (slot.used, slot.pid, slot.wait)
            };
            let state = task_state(schedule, task_id);

            if keyboard_wake_matches(used, slot_pid, pid, wait, state) {
                if BLOCKING_TEST_ACTIVE.load(Ordering::SeqCst) {
                    BLOCKING_FALLBACK_DEADLINE.store(0, Ordering::SeqCst);
                }

                if CORRUPT_BLOCKED_FRAME.swap(false, Ordering::SeqCst) {
                    (*slots())[index].frame[FRAME_RIP] = USER_ADDRESS_LIMIT.saturating_add(0x1000);
                    BLOCKED_FRAME_WAS_CORRUPTED.store(true, Ordering::SeqCst);
                }
                let _ = schedule.wake(task_id);
            }
        }
    }
}

/// Manual-boot-safe timeout for the test-only blocking keyboard reader.
///
/// QEMU injects a real PS/2 key at the survivor marker, which cancels this
/// deadline through `notify_keyboard_event`. If no key arrives (manual or
/// physical boot), the timer handler queues a synthetic test event and wakes
/// the blocked owner once. The caller prints a fallback marker after the test
/// so the QEMU harness can reject runs that did not use injected input.
fn maybe_complete_blocking_timeout(now: u64) {
    if !BLOCKING_TEST_ACTIVE.load(Ordering::SeqCst) {
        return;
    }

    let deadline = BLOCKING_FALLBACK_DEADLINE.load(Ordering::SeqCst);

    if deadline == 0 || now < deadline {
        return;
    }

    let owner = crate::drivers::keyboard::input_owner();

    if owner == 0 {
        BLOCKING_FALLBACK_DEADLINE.store(0, Ordering::SeqCst);
        return;
    }

    let mut waiter_blocked = false;

    // Safety: the scheduler and slots are static and single-core; interrupts
    // are disabled in the timer handler.
    unsafe {
        let schedule = &*scheduler();

        for index in 1..MAX_TASKS {
            let task_id = index as TaskId;
            let slot = &(*slots())[index];

            if slot.used
                && slot.pid == owner
                && matches!(slot.wait, WaitDescriptor::KeyboardInput { .. })
                && task_state(schedule, task_id) == TaskState::Blocked
            {
                waiter_blocked = true;
                break;
            }
        }
    }

    if !waiter_blocked {
        BLOCKING_FALLBACK_DEADLINE.store(0, Ordering::SeqCst);
        return;
    }

    if crate::drivers::keyboard::queue_test_event_for(
        owner,
        crate::drivers::keyboard::ServiceEvent {
            code: 0,
            pressed: true,
            modifiers: 0,
        },
    ) {
        BLOCKING_FALLBACK_DEADLINE.store(0, Ordering::SeqCst);
        BLOCKING_FALLBACK_USED.store(true, Ordering::SeqCst);
        notify_keyboard_event(owner);
    }
}

/// Kernel entry that starts the first user task.
extern "C" fn launch_entry() -> ! {
    // Clear inherited FS/GS, SYSCALL and unowned CR4 state explicitly before
    // any concurrent user launch instead of relying on an earlier sequential
    // test to have done it.
    // Safety: interrupts are disabled, the kernel root is active and the
    // caller refuses to enter ring 3 on failure.
    unsafe {
        if let Err(reason) = crate::arch::x86_64::user::clear_user_entry_state() {
            abort(reason);
        }
    }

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
    CORRUPT_SAVED_MXCSR.store(false, Ordering::SeqCst);
    CORRUPT_KEY_DESTINATION.store(false, Ordering::SeqCst);
    REVOKE_KEY_OWNER_ON_WAKE.store(false, Ordering::SeqCst);
    SLEEP_TEST_TASK.store(0, Ordering::SeqCst);
    SLEEP_TEST_TICKS.store(0, Ordering::SeqCst);
    BLOCKING_TEST_ACTIVE.store(false, Ordering::SeqCst);
    BLOCKING_SURVIVOR_PROGRESS.store(false, Ordering::SeqCst);
    SYNTHETIC_KEY_WAKE.store(false, Ordering::SeqCst);
    BLOCKING_FALLBACK_DEADLINE.store(0, Ordering::SeqCst);
    BLOCKING_FALLBACK_USED.store(false, Ordering::SeqCst);
    CLEANUP_WAIT_TEST_ACTIVE.store(false, Ordering::SeqCst);
    CLEANUP_BLOCKED_TEST_ACTIVE.store(false, Ordering::SeqCst);
    CLEANUP_WAIT_OBSERVED.store(false, Ordering::SeqCst);
    CLEANUP_WAIT_CLEARED.store(false, Ordering::SeqCst);
    CLEANUP_STALE_WAKE_REJECTED.store(false, Ordering::SeqCst);
    CORRUPT_BLOCKED_FRAME.store(false, Ordering::SeqCst);
    BLOCKED_FRAME_WAS_CORRUPTED.store(false, Ordering::SeqCst);
    KEY_EVENT_PRESERVED.store(false, Ordering::SeqCst);
    KEY_EVENT_DELIVERED.store(false, Ordering::SeqCst);
    SLEEP_WAKE_YIELDS.store(0, Ordering::SeqCst);
    IDLE_ENTRIES.store(0, Ordering::SeqCst);
    CURRENT_TASK.store(0, Ordering::SeqCst);
    KERNEL_CR3.store(0, Ordering::SeqCst);
    IDLE_ACTIVE.store(false, Ordering::SeqCst);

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
            wait: WaitDescriptor::None,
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

/// Image index alias used to corrupt the saved MXCSR of the yield test image.
const CORRUPT_MXCSR_IMAGE: usize = 19;

/// Image index of the blocking keyboard reader test program.
const KB_READER_IMAGE: usize = 20;

/// Image index of the yielding survivor test program.
const KB_SURVIVOR_IMAGE: usize = 21;

/// Image index of the parent that spawns and waits for a sleeping child.
const WAIT_PARENT_IMAGE: usize = 22;

/// Image index of the parent that exits while a spawned child sleeps.
const CLEANUP_PARENT_IMAGE: usize = 23;

/// Image index of the parent that exits while a spawned child blocks on input.
const CLEANUP_BLOCKED_PARENT_IMAGE: usize = 24;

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

    if image_index == CORRUPT_MXCSR_IMAGE {
        CORRUPT_SAVED_MXCSR.store(true, Ordering::SeqCst);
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

/// Launches the minimal trusted supervisor and waits for its end.
///
/// The supervisor receives one kernel-granted `ServiceControl` handle. It
/// starts startup and storage services, queries the storage service's real
/// state (or, only in the isolated storage-probe diagnostic build, runs the
/// probe fixture), and then starts the persistent Terminal after startup.
/// Returns true only when the supervisor exits cleanly: all descendants are
/// reaped, ownership is released, the kernel root is active and every frame
/// is reclaimed.
pub fn run_supervisor(image: &[u8]) -> bool {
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
                crate::serial::write_string("[SVC] Supervisor create failed: ");
                crate::serial::write_line(error.description());
            }
            return false;
        }
    };

    if crate::capability::install(
        handle.pid,
        nova_security::ObjectType::ServiceControl,
        1,
        nova_security::Rights::SERVICE_START,
    )
    .is_err()
    {
        cleanup_root_setup(handle.pid);
        return spawn_setup_failure("supervisor control capability grant failed");
    }

    if let Err(reason) = register_task(1, handle.pid, &loaded) {
        cleanup_root_setup(handle.pid);
        return spawn_setup_failure(reason);
    }

    // Safety: the scheduler is single-core and the boot path owns it.
    if unsafe { (*scheduler()).start(1) }.is_err() {
        cleanup_root_setup(handle.pid);
        return spawn_setup_failure("the supervisor task did not start");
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

    unsafe {
        crate::serial::write_string("[SVC] Launching supervisor, PID ");
        crate::write_number(handle.pid);
        crate::serial::write_line(".");
    }

    ACTIVE.store(true, Ordering::SeqCst);

    unsafe {
        // Safety: the supervisor task and launch context are ready. The boot
        // stack remains live in `RETURN_CONTEXT`.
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

    let ownership_released_before_fallback = !display_service_has_owner() && !keyboard_has_owner();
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
        && scheduler_is_clean();
    let ownership_released =
        ownership_released_before_fallback && !display_service_has_owner() && !keyboard_has_owner();
    let outcome_ok = state == crate::process::ProcessState::Exited
        && exit_code == 0
        && faults == 0
        && task_released
        && cleanup_ok
        && kernel_active
        && reclaimed
        && ownership_released;

    unsafe {
        crate::serial::write_string("[SVC] Supervisor exit code ");
        crate::write_number(exit_code);
        crate::serial::write_string(", contained faults ");
        crate::write_number(faults);
        crate::serial::write_line("");

        if outcome_ok {
            crate::serial::write_line(
                "[SVC] Supervisor verified: all frames reclaimed, ownership released.",
            );
        } else {
            crate::serial::write_line(
                "[SVC] Supervisor FAILED: cleanup or state verification failed.",
            );
        }
    }

    outcome_ok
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

/// Observations captured after one two-root scheduler test run.
struct TwoRootRun {
    state_a: crate::process::ProcessState,
    state_b: crate::process::ProcessState,
    exit_a: u64,
    exit_b: u64,
    faults: u64,
    kernel_active: bool,
    task_released: bool,
    cleanup_ok: bool,
    reclaimed: bool,
    ownership_released: bool,
    blocking_progress: bool,
    event_delivered: bool,
    event_preserved: bool,
    sleep_wake_yields: u64,
    idle_entries: u64,
    cleanup_wait_observed: bool,
    cleanup_wait_cleared: bool,
    cleanup_stale_wake_rejected: bool,
    blocking_fallback_used: bool,
}

/// Runs two isolated root processes with test-owned hooks and captures state.
fn run_two_roots<F: FnOnce(u64, u64) -> bool>(
    image_a: usize,
    image_b: Option<usize>,
    setup: F,
) -> Result<TwoRootRun, &'static str> {
    if active() {
        return Err("the concurrent scheduler is already active");
    }

    if !crate::process::retry_pending_cleanups() {
        return Err("pending process cleanup failed");
    }

    if crate::process::live_count() != 0 {
        return Err("the process table is not empty");
    }

    if !scheduler_is_clean() {
        return Err("scheduler task slots are not released");
    }

    if display_service_has_owner() || keyboard_has_owner() {
        return Err("surface or keyboard ownership was not released before test setup");
    }

    reset_state();

    let baseline_frames = crate::process::allocated_frames();
    let image_bytes_a = crate::user_images::image(image_a).ok_or("the test image is missing")?;
    let (handle_a, loaded_a) =
        crate::process::create(image_bytes_a).map_err(crate::process::CreateError::description)?;

    let mut handle_b = None;
    let mut loaded_b = None;

    if let Some(index_b) = image_b {
        let image_bytes_b =
            crate::user_images::image(index_b).ok_or("the second test image is missing")?;

        match crate::process::create(image_bytes_b) {
            Ok((handle, loaded)) => {
                handle_b = Some(handle);
                loaded_b = Some(loaded);
            }
            Err(error) => {
                cleanup_processes(handle_a.pid, 0);
                return Err(error.description());
            }
        }
    }

    let pid_b = handle_b.map_or(0, |handle| handle.pid);

    if let Err(reason) = register_task(1, handle_a.pid, &loaded_a) {
        cleanup_processes(handle_a.pid, pid_b);
        return Err(reason);
    }

    if let (Some(handle), Some(loaded)) = (handle_b, loaded_b.as_ref())
        && let Err(reason) = register_task(2, handle.pid, loaded)
    {
        cleanup_processes(handle_a.pid, pid_b);
        return Err(reason);
    }

    if !setup(handle_a.pid, pid_b) {
        cleanup_processes(handle_a.pid, pid_b);
        return Err("test setup failed");
    }

    // Safety: the scheduler is single-core and the boot path owns it.
    if unsafe { (*scheduler()).start(1) }.is_err() {
        cleanup_processes(handle_a.pid, pid_b);
        return Err("the first test task did not start");
    }

    if let Err(reason) = interrupts::start_scheduler_tick() {
        cleanup_processes(handle_a.pid, pid_b);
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
        cleanup_processes(handle_a.pid, pid_b);
        return Err(reason);
    }

    ACTIVE.store(true, Ordering::SeqCst);

    unsafe {
        // Safety: the test tasks and launch context are ready. The boot stack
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

    let state_a = crate::process::state(handle_a.pid);
    let state_b = handle_b.map_or(crate::process::ProcessState::Empty, |handle| {
        crate::process::state(handle.pid)
    });
    let exit_a = crate::process::exit_code(handle_a.pid).unwrap_or(u64::MAX);
    let exit_b = handle_b
        .and_then(|handle| crate::process::exit_code(handle.pid))
        .unwrap_or(0);
    let faults = USER_FAULTS.load(Ordering::SeqCst);
    let kernel_active = process::kernel_root_active();
    let task_released = scheduler_is_clean()
        && crate::process::task_id(handle_a.pid).is_none()
        && handle_b.is_none_or(|handle| crate::process::task_id(handle.pid).is_none());
    let ownership_released_before_fallback = !display_service_has_owner() && !keyboard_has_owner();
    let blocking_progress = BLOCKING_SURVIVOR_PROGRESS.load(Ordering::SeqCst);
    let event_delivered = KEY_EVENT_DELIVERED.load(Ordering::SeqCst);
    let event_preserved = KEY_EVENT_PRESERVED.load(Ordering::SeqCst);
    let sleep_wake_yields = SLEEP_WAKE_YIELDS.load(Ordering::SeqCst);
    let idle_entries = IDLE_ENTRIES.load(Ordering::SeqCst);
    let cleanup_wait_observed = CLEANUP_WAIT_OBSERVED.load(Ordering::SeqCst);
    let cleanup_wait_cleared = CLEANUP_WAIT_CLEARED.load(Ordering::SeqCst);
    let cleanup_stale_wake_rejected = CLEANUP_STALE_WAKE_REJECTED.load(Ordering::SeqCst);
    let blocking_fallback_used = BLOCKING_FALLBACK_USED.load(Ordering::SeqCst);

    let cleanup_ok = cleanup_processes(handle_a.pid, pid_b);
    let ownership_released =
        ownership_released_before_fallback && !display_service_has_owner() && !keyboard_has_owner();
    let reclaimed = crate::process::allocated_frames() == baseline_frames
        && crate::process::live_count() == 0
        && process::kernel_root_active()
        && scheduler_is_clean();

    reset_state();

    Ok(TwoRootRun {
        state_a,
        state_b,
        exit_a,
        exit_b,
        faults,
        kernel_active,
        task_released,
        cleanup_ok,
        reclaimed,
        ownership_released,
        blocking_progress,
        event_delivered,
        event_preserved,
        sleep_wake_yields,
        idle_entries,
        cleanup_wait_observed,
        cleanup_wait_cleared,
        cleanup_stale_wake_rejected,
        blocking_fallback_used,
    })
}

/// Prints one blocking/timer test result marker.
fn report_blocking_result(ok: bool, name: &'static str) -> bool {
    unsafe {
        crate::serial::write_string("[SCHED] ");
        crate::serial::write_string(name);
        crate::serial::write_line(if ok { " passed." } else { " FAILED." });
    }

    ok
}

/// Runs the blocking, wake-up, timer, cleanup and fault tests.
///
pub fn run_blocking_tests() -> bool {
    unsafe {
        crate::serial::write_line("[SCHED] Blocking and timer tests started.");
    }

    let mut all_ok = true;

    let immediate_ok = match run_two_roots(KB_READER_IMAGE, None, |pid_a, _| {
        if crate::drivers::keyboard::set_synthetic_test_input_owner(pid_a).is_err() {
            return false;
        }

        crate::drivers::keyboard::queue_test_event_for(
            pid_a,
            crate::drivers::keyboard::ServiceEvent {
                code: 0x41,
                pressed: true,
                modifiers: 0,
            },
        )
    }) {
        Ok(run) => {
            run.state_a == crate::process::ProcessState::Exited
                && run.exit_a == 10
                && run.faults == 0
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed
                && run.ownership_released
        }
        Err(_) => false,
    };
    all_ok &= report_blocking_result(immediate_ok, "Immediate key read test");

    unsafe {
        crate::serial::write_line("[SCHED] Blocking input test started.");
    }

    let (blocking_ok, blocking_fallback_used) =
        match run_two_roots(KB_READER_IMAGE, Some(KB_SURVIVOR_IMAGE), |pid_a, _| {
            if crate::drivers::keyboard::set_input_owner(pid_a).is_err() {
                return false;
            }

            BLOCKING_TEST_ACTIVE.store(true, Ordering::SeqCst);
            BLOCKING_SURVIVOR_PROGRESS.store(false, Ordering::SeqCst);
            true
        }) {
            Ok(run) => {
                let fallback_used = run.blocking_fallback_used;
                let ok = run.state_a == crate::process::ProcessState::Exited
                    && run.state_b == crate::process::ProcessState::Exited
                    && run.exit_a == 10
                    && run.exit_b == 0
                    && run.faults == 0
                    && run.kernel_active
                    && run.task_released
                    && run.cleanup_ok
                    && run.reclaimed
                    && run.ownership_released
                    && run.blocking_progress
                    && run.event_delivered;
                (ok, fallback_used)
            }
            Err(_) => (false, false),
        };

    if blocking_fallback_used {
        unsafe {
            crate::serial::write_line("[SCHED] Blocking input timeout fallback.");
        }
    }
    all_ok &= report_blocking_result(blocking_ok, "Blocking input test");

    let copy_fault_ok = match run_two_roots(KB_READER_IMAGE, Some(KB_SURVIVOR_IMAGE), |pid_a, _| {
        if crate::drivers::keyboard::set_synthetic_test_input_owner(pid_a).is_err() {
            return false;
        }

        CORRUPT_KEY_DESTINATION.store(true, Ordering::SeqCst);
        SYNTHETIC_KEY_WAKE.store(true, Ordering::SeqCst);
        true
    }) {
        Ok(run) => {
            run.state_a == crate::process::ProcessState::Exited
                && run.state_b == crate::process::ProcessState::Exited
                && run.exit_a == 11
                && run.exit_b == 0
                && run.faults == 0
                && run.event_preserved
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed
                && run.ownership_released
        }
        Err(_) => false,
    };
    all_ok &= report_blocking_result(copy_fault_ok, "Keyboard copy fault test");

    let revocation_ok = match run_two_roots(KB_READER_IMAGE, Some(KB_SURVIVOR_IMAGE), |pid_a, _| {
        if crate::drivers::keyboard::set_synthetic_test_input_owner(pid_a).is_err() {
            return false;
        }

        REVOKE_KEY_OWNER_ON_WAKE.store(true, Ordering::SeqCst);
        SYNTHETIC_KEY_WAKE.store(true, Ordering::SeqCst);
        true
    }) {
        Ok(run) => {
            run.state_a == crate::process::ProcessState::Exited
                && run.state_b == crate::process::ProcessState::Exited
                && run.exit_a == 12
                && run.exit_b == 0
                && run.faults == 0
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed
                && run.ownership_released
        }
        Err(_) => false,
    };
    all_ok &= report_blocking_result(revocation_ok, "Keyboard revocation test");

    let blocked_frame_ok =
        match run_two_roots(KB_READER_IMAGE, Some(KB_SURVIVOR_IMAGE), |pid_a, _| {
            if crate::drivers::keyboard::set_synthetic_test_input_owner(pid_a).is_err() {
                return false;
            }

            CORRUPT_BLOCKED_FRAME.store(true, Ordering::SeqCst);
            SYNTHETIC_KEY_WAKE.store(true, Ordering::SeqCst);
            true
        }) {
            Ok(run) => {
                run.state_a == crate::process::ProcessState::Faulted
                    && run.state_b == crate::process::ProcessState::Exited
                    && run.exit_a == (nova_process::FAULT_EXIT_BASE | 13)
                    && run.exit_b == 0
                    && run.faults == 1
                    && run.kernel_active
                    && run.task_released
                    && run.cleanup_ok
                    && run.reclaimed
                    && run.ownership_released
            }
            Err(_) => false,
        };
    all_ok &= report_blocking_result(blocked_frame_ok, "Blocked frame corruption test");

    let sleep_ok = match run_two_roots(
        INVALID_SAVED_FRAME_IMAGE,
        Some(KB_SURVIVOR_IMAGE),
        |_, _| {
            SLEEP_TEST_TASK.store(1, Ordering::SeqCst);
            SLEEP_TEST_TICKS.store(5, Ordering::SeqCst);
            true
        },
    ) {
        Ok(run) => {
            run.state_a == crate::process::ProcessState::Exited
                && run.state_b == crate::process::ProcessState::Exited
                && run.exit_a == 0
                && run.exit_b == 0
                && run.faults == 0
                && run.sleep_wake_yields >= 1
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed
                && run.ownership_released
        }
        Err(_) => false,
    };
    all_ok &= report_blocking_result(sleep_ok, "Sleep timer test");

    let wait_idle_ok = match run_two_roots(WAIT_PARENT_IMAGE, None, |_, _| {
        SLEEP_TEST_TASK.store(2, Ordering::SeqCst);
        SLEEP_TEST_TICKS.store(4, Ordering::SeqCst);
        true
    }) {
        Ok(run) => {
            run.state_a == crate::process::ProcessState::Exited
                && run.exit_a == 0
                && run.faults == 0
                && run.sleep_wake_yields >= 1
                && run.idle_entries >= 1
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed
                && run.ownership_released
        }
        Err(_) => false,
    };
    all_ok &= report_blocking_result(wait_idle_ok, "Wait idle test");

    let cleanup_sleep_ok =
        match run_two_roots(CLEANUP_PARENT_IMAGE, Some(KB_SURVIVOR_IMAGE), |_, _| {
            SLEEP_TEST_TASK.store(3, Ordering::SeqCst);
            SLEEP_TEST_TICKS.store(4, Ordering::SeqCst);
            CLEANUP_WAIT_TEST_ACTIVE.store(true, Ordering::SeqCst);
            true
        }) {
            Ok(run) => {
                run.state_a == crate::process::ProcessState::Exited
                    && run.state_b == crate::process::ProcessState::Exited
                    && run.exit_a == 90
                    && run.exit_b == 0
                    && run.faults == 0
                    && run.cleanup_wait_observed
                    && run.cleanup_wait_cleared
                    && run.cleanup_stale_wake_rejected
                    && run.kernel_active
                    && run.task_released
                    && run.cleanup_ok
                    && run.reclaimed
                    && run.ownership_released
            }
            Err(_) => false,
        };
    all_ok &= report_blocking_result(cleanup_sleep_ok, "Cleanup while sleeping test");

    let cleanup_blocked_ok = match run_two_roots(CLEANUP_BLOCKED_PARENT_IMAGE, None, |_, _| {
        CLEANUP_WAIT_TEST_ACTIVE.store(true, Ordering::SeqCst);
        CLEANUP_BLOCKED_TEST_ACTIVE.store(true, Ordering::SeqCst);
        true
    }) {
        Ok(run) => {
            run.state_a == crate::process::ProcessState::Exited
                && run.exit_a == 91
                && run.faults == 0
                && run.cleanup_wait_observed
                && run.cleanup_wait_cleared
                && run.cleanup_stale_wake_rejected
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed
                && run.ownership_released
        }
        Err(_) => false,
    };
    all_ok &= report_blocking_result(cleanup_blocked_ok, "Cleanup while blocked test");

    let fpu_rejection_ok = match run_user_program(CORRUPT_MXCSR_IMAGE) {
        Ok(run) => {
            run.state == crate::process::ProcessState::Faulted
                && run.exit_code == (nova_process::FAULT_EXIT_BASE | 13)
                && run.faults == 1
                && run.yielded == 1
                && run.kernel_active
                && run.task_released
                && run.cleanup_ok
                && run.reclaimed
        }
        Err(_) => false,
    };
    all_ok &= report_blocking_result(fpu_rejection_ok, "FPU state rejection test");

    report_blocking_result(all_ok, "Blocking and timer tests")
}
