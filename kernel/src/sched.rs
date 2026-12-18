//! Single-core scheduler boot tests and legacy kernel-task support.
//!
//! `nova-sched` owns the round-robin policy. This module owns the legacy
//! kernel-task test records, reserved stacks and boot tests. While the
//! concurrent user scheduler is inactive, the calibrated timer calls
//! [`on_tick`] and the legacy preemption path from the interrupt handler.
//!
//! The active user scheduling, blocking/wait, idle and user timer-preemption
//! paths live in [`super::user_sched`]. K4.6 proved the policy and calibrated
//! tick; K4.7 proved cooperative kernel context switches; K4.8 proved
//! interrupt-driven kernel-task preemption; the concurrent user path now
//! performs validated ring-3 preemption with CR3 and eager FPU switching.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use nova_sched::{MAX_TASKS, Scheduler, TaskId, TaskKind, TaskState, task_kind, task_state};
use nova_syscall::{ERROR_INVALID, PING_VALUE, SYS_ADD, SYS_PING, SYS_VERSION, VERSION_VALUE};

use super::arch::x86_64::context::{self, Context};
use super::arch::x86_64::syscall;

/// Stack size reserved for one test task.
const TASK_STACK_SIZE: usize = 16 * 1024;

/// Number of scheduler ticks used by one timed window.
const TEST_TICKS: u64 = 5;

/// Number of scheduler ticks used by the policy test.
const POLICY_TICKS: u64 = 5;

/// Number of preemption switches required by the preemption test.
const PREEMPT_LIMIT: u64 = 8;

/// Capacity of the selection log.
const ORDER_CAPACITY: usize = 8;

/// Task identifier for the first test task.
const TASK_A: TaskId = 1;

/// Task identifier for the second test task.
const TASK_B: TaskId = 2;

/// Task identifier for the third test task.
const TASK_C: TaskId = 3;

/// Task identifier for the user process.
const PROCESS_TASK: TaskId = 4;

/// A 16-byte-aligned task stack.
#[repr(align(16))]
struct TaskStack([u8; TASK_STACK_SIZE]);

static mut STACK_A: TaskStack = TaskStack([0; TASK_STACK_SIZE]);
static mut STACK_B: TaskStack = TaskStack([0; TASK_STACK_SIZE]);
static mut STACK_C: TaskStack = TaskStack([0; TASK_STACK_SIZE]);

/// Persistent scheduler state. The interrupt handler and the boot code use the
/// same instance on the single bootstrap processor.
static mut SCHEDULER: Scheduler = Scheduler::new();

/// Saved boot context, used to return from the switch test.
static mut BOOT_CONTEXT: Context = Context::new();

/// Saved context for task A.
static mut CONTEXT_A: Context = Context::new();

/// Saved context for task B.
static mut CONTEXT_B: Context = Context::new();

/// Number of context switches performed by the switch test.
static SWITCH_COUNT: AtomicU64 = AtomicU64::new(0);

/// Non-zero when a task aborted the switch test.
static SWITCH_FAILED: AtomicU64 = AtomicU64::new(0);

/// Saved context of the running task, or zero when preemption is off.
static PREEMPT_CONTEXT: AtomicU64 = AtomicU64::new(0);

/// Task identifier of the running task during the preemption test.
static PREEMPT_TASK: AtomicU64 = AtomicU64::new(0);

/// Number of timer-driven task switches.
static PREEMPT_SWITCHES: AtomicU64 = AtomicU64::new(0);

/// Non-zero when the preemption test failed.
static PREEMPT_FAILED: AtomicU64 = AtomicU64::new(0);

/// Loop iterations completed by task A.
static PREEMPT_LOOPS_A: AtomicU64 = AtomicU64::new(0);

/// Loop iterations completed by task B.
static PREEMPT_LOOPS_B: AtomicU64 = AtomicU64::new(0);

/// Syscalls issued from the preemptible task loops.
static PREEMPT_SYSCALLS: AtomicU64 = AtomicU64::new(0);

/// Scheduler ticks delivered by the timer interrupt.
static TICK_COUNT: AtomicU64 = AtomicU64::new(0);

/// Number of selection-log entries.
static ORDER_LEN: AtomicU64 = AtomicU64::new(0);

/// Selection log for the last test window.
static ORDER: [AtomicU64; ORDER_CAPACITY] = [const { AtomicU64::new(0) }; ORDER_CAPACITY];

/// Selection count per task identifier.
///
/// The array covers every scheduler task slot, including the reserved idle
/// slot and the user task, so the timer handler never indexes past the end.
static SLICES: [AtomicU64; MAX_TASKS] = [const { AtomicU64::new(0) }; MAX_TASKS];

/// Returns the scheduler pointer.
fn scheduler() -> *mut Scheduler {
    core::ptr::addr_of_mut!(SCHEDULER)
}

/// Records one timer tick while the concurrent user scheduler is active.
///
/// The user scheduler owns its own monotonic tick counter and selection path;
/// this counter remains the shared boot-test observation counter.
pub fn record_timer_tick() {
    TICK_COUNT.fetch_add(1, Ordering::SeqCst);
}

/// Advances the legacy kernel scheduler by one tick.
///
/// Used only by the kernel-task boot tests while the concurrent user scheduler
/// is inactive. Returns the selected task so the interrupt path can preempt.
pub fn on_tick() -> Option<TaskId> {
    TICK_COUNT.fetch_add(1, Ordering::SeqCst);

    // Safety: the kernel is single-core, timer entry clears IF and the boot
    // code reads the scheduler only with interrupts disabled.
    let selected = unsafe { (*scheduler()).tick() };

    if let Some(id) = selected {
        if let Some(slice) = SLICES.get(usize::from(id)) {
            slice.fetch_add(1, Ordering::SeqCst);
        }

        let index = ORDER_LEN.fetch_add(1, Ordering::SeqCst) as usize;

        if index < ORDER.len() {
            ORDER[index].store(u64::from(id), Ordering::SeqCst);
        }
    }

    selected
}

/// Clears the per-window counters.
fn reset_counters() {
    TICK_COUNT.store(0, Ordering::SeqCst);
    ORDER_LEN.store(0, Ordering::SeqCst);

    for slot in &ORDER {
        slot.store(0, Ordering::SeqCst);
    }

    for slot in &SLICES {
        slot.store(0, Ordering::SeqCst);
    }
}

/// Returns the top of one reserved task stack.
fn stack_top(stack: *mut u8) -> u64 {
    stack as u64 + TASK_STACK_SIZE as u64
}

/// Creates the three test tasks and starts the first one.
fn setup_tasks() -> Result<(), &'static str> {
    // Safety: this single-core boot path replaces the scheduler only while
    // interrupts are disabled and no other code uses it.
    unsafe {
        scheduler().write(Scheduler::new());
    }

    // Safety: each address identifies reserved static storage.
    let a = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_A.0).cast::<u8>()) };
    let b = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_B.0).cast::<u8>()) };
    let c = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_C.0).cast::<u8>()) };

    // Safety: the pointer is valid and the boot path has exclusive access.
    let sched = unsafe { &mut *scheduler() };

    sched.add(TASK_A, a).map_err(|error| error.description())?;
    sched.add(TASK_B, b).map_err(|error| error.description())?;
    sched.add(TASK_C, c).map_err(|error| error.description())?;
    sched.start(TASK_A).map_err(|error| error.description())?;

    if task_state(sched, TASK_A) != TaskState::Running || sched.current() != Some(TASK_A) {
        return Err("the first task did not start");
    }

    Ok(())
}

/// Returns true when the selection log matches the expected task order.
fn order_matches(expected: &[TaskId]) -> bool {
    if ORDER_LEN.load(Ordering::SeqCst) != expected.len() as u64 {
        return false;
    }

    expected
        .iter()
        .enumerate()
        .all(|(index, id)| ORDER[index].load(Ordering::SeqCst) == u64::from(*id))
}

/// Returns a short task name.
fn task_name(id: TaskId) -> &'static str {
    match id {
        TASK_A => "A",
        TASK_B => "B",
        TASK_C => "C",
        _ => "?",
    }
}

/// Writes the selection log over the serial port.
fn report_order() {
    let length = ORDER_LEN.load(Ordering::SeqCst).min(ORDER.len() as u64) as usize;

    for slot in ORDER.iter().take(length) {
        let id = slot.load(Ordering::SeqCst) as TaskId;

        unsafe {
            crate::serial::write_string(" ");
            crate::serial::write_string(task_name(id));
        }
    }
}

/// Runs the deterministic round-robin policy checks.
fn run_policy_test() -> bool {
    reset_counters();

    for _ in 0..POLICY_TICKS {
        let _ = on_tick();
    }

    let expected = [TASK_B, TASK_C, TASK_A, TASK_B, TASK_C];
    let first_ok = order_matches(&expected) && TICK_COUNT.load(Ordering::SeqCst) == POLICY_TICKS;

    unsafe {
        crate::serial::write_string("[SCHED] Round-robin selections:");
        report_order();
        crate::serial::write_line("");

        crate::serial::write_string("[SCHED] Policy slices: A ");
        crate::write_number(SLICES[usize::from(TASK_A)].load(Ordering::SeqCst));
        crate::serial::write_string(", B ");
        crate::write_number(SLICES[usize::from(TASK_B)].load(Ordering::SeqCst));
        crate::serial::write_string(", C ");
        crate::write_number(SLICES[usize::from(TASK_C)].load(Ordering::SeqCst));
        crate::serial::write_line("");
    }

    if !first_ok {
        unsafe {
            crate::serial::write_line("[SCHED] Round-robin policy FAILED.");
        }

        return false;
    }

    // Finish A. The next two ticks must skip it and select B, then C.
    reset_counters();

    // Safety: the boot path has exclusive access while interrupts are off.
    let finished = unsafe { (*scheduler()).finish(TASK_A) };

    if finished.is_err() {
        unsafe {
            crate::serial::write_line("[SCHED] Finishing task A failed.");
        }

        return false;
    }

    let _ = on_tick();
    let _ = on_tick();

    let finished_ok =
        order_matches(&[TASK_B, TASK_C]) && unsafe { (*scheduler()).current() } == Some(TASK_C);

    unsafe {
        crate::serial::write_string("[SCHED] Finished-task selections:");
        report_order();
        crate::serial::write_line("");
    }

    if !finished_ok {
        unsafe {
            crate::serial::write_line("[SCHED] Finished-task policy FAILED.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[SCHED] Round-robin policy passed.");
    }

    true
}

/// Runs the calibrated timer and scheduler tick window.
fn run_tick_test() -> bool {
    reset_counters();

    if let Err(reason) = setup_tasks() {
        unsafe {
            crate::serial::write_string("[SCHED] Task setup failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    if let Err(reason) = super::arch::x86_64::interrupts::start_scheduler_tick() {
        unsafe {
            crate::serial::write_string("[SCHED] Tick start failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    let tsc_hz = super::arch::x86_64::interrupts::tsc_frequency_hz();

    if tsc_hz == 0 {
        unsafe {
            crate::serial::write_line("[SCHED] The TSC rate is not calibrated.");
        }

        super::arch::x86_64::interrupts::stop_scheduler_tick();

        return false;
    }

    let timeout = tsc_hz / 2;

    // Safety: this bounded window is the only place that enables interrupts.
    unsafe {
        asm!("sti", options(nomem, nostack));
    }

    let start = super::arch::x86_64::interrupts::read_tsc();

    while TICK_COUNT.load(Ordering::SeqCst) < TEST_TICKS
        && super::arch::x86_64::interrupts::read_tsc().wrapping_sub(start) < timeout
    {
        core::hint::spin_loop();
    }

    let elapsed = super::arch::x86_64::interrupts::read_tsc().wrapping_sub(start);

    // Safety: leave the timer test with interrupts disabled again.
    unsafe {
        asm!("cli", options(nomem, nostack));
    }

    let ticks = TICK_COUNT.load(Ordering::SeqCst);

    super::arch::x86_64::interrupts::stop_scheduler_tick();

    let expected_cycles = tsc_hz / 100 * TEST_TICKS;
    let rate_ok = elapsed > 0
        && elapsed >= expected_cycles / 2
        && elapsed <= expected_cycles.saturating_mul(2);
    let observed_hz = tsc_hz
        .saturating_mul(ticks)
        .checked_div(elapsed)
        .unwrap_or(0);

    unsafe {
        crate::serial::write_string("[SCHED] Scheduler tick observed: ");
        crate::write_number(ticks);
        crate::serial::write_line("");

        crate::serial::write_string("[SCHED] Observed scheduler rate: ");
        crate::write_number(observed_hz);
        crate::serial::write_line(" Hz");
    }

    let order_ok = order_matches(&[TASK_B, TASK_C, TASK_A, TASK_B, TASK_C]);

    if ticks < TEST_TICKS || !rate_ok || !order_ok {
        unsafe {
            crate::serial::write_line("[SCHED] Scheduler tick window FAILED.");
        }

        return false;
    }

    true
}

/// Records one task entry in the selection log.
fn record_switch(id: TaskId) {
    SWITCH_COUNT.fetch_add(1, Ordering::SeqCst);

    let index = ORDER_LEN.fetch_add(1, Ordering::SeqCst) as usize;

    if index < ORDER.len() {
        ORDER[index].store(u64::from(id), Ordering::SeqCst);
    }
}

/// Aborts the switch test and returns to the boot context.
fn task_abort(from: *mut Context, reason: &'static str) -> ! {
    unsafe {
        crate::serial::write_string("[SCHED] Switch test FAILED: ");
        crate::serial::write_line(reason);

        SWITCH_FAILED.store(1, Ordering::SeqCst);

        context::switch(from, core::ptr::addr_of!(BOOT_CONTEXT));
    }

    loop {
        core::hint::spin_loop();
    }
}

/// First test task. It selects B, switches, resumes and selects B again.
extern "C" fn task_a_entry() -> ! {
    record_switch(TASK_A);

    let a_context = core::ptr::addr_of_mut!(CONTEXT_A);
    let b_context = core::ptr::addr_of!(CONTEXT_B);

    // Safety: interrupts are disabled and both contexts are prepared.
    if unsafe { (*scheduler()).tick() } != Some(TASK_B) {
        task_abort(a_context, "task A did not select B");
    }

    // Safety: the contexts are live and the stacks are reserved.
    unsafe {
        context::switch(a_context, b_context);
    }

    record_switch(TASK_A);

    if unsafe { (*scheduler()).tick() } != Some(TASK_B) {
        task_abort(a_context, "task A did not select B again");
    }

    unsafe {
        context::switch(a_context, b_context);
    }

    loop {
        core::hint::spin_loop();
    }
}

/// Second test task. It selects A, resumes, then returns to boot.
extern "C" fn task_b_entry() -> ! {
    record_switch(TASK_B);

    let b_context = core::ptr::addr_of_mut!(CONTEXT_B);
    let a_context = core::ptr::addr_of!(CONTEXT_A);

    if unsafe { (*scheduler()).tick() } != Some(TASK_A) {
        task_abort(b_context, "task B did not select A");
    }

    // Safety: the contexts are live and the stacks are reserved.
    unsafe {
        context::switch(b_context, a_context);
    }

    record_switch(TASK_B);

    // Safety: this is the last task action. Finishing the task clears the
    // current selection before the boot context resumes.
    unsafe {
        let _ = (*scheduler()).finish(TASK_B);

        context::switch(b_context, core::ptr::addr_of!(BOOT_CONTEXT));
    }

    loop {
        core::hint::spin_loop();
    }
}

/// Runs the two-task context switch test.
///
/// The boot context switches to A. A selects B and switches. B selects A and
/// switches. A selects B again and switches. B returns to the boot context.
/// The expected entry order is `A B A B` with four switches.
fn run_switch_test() -> bool {
    reset_counters();
    SWITCH_COUNT.store(0, Ordering::SeqCst);
    SWITCH_FAILED.store(0, Ordering::SeqCst);

    if let Err(reason) = setup_tasks() {
        unsafe {
            crate::serial::write_string("[SCHED] Switch task setup failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    // The switch test uses two tasks. Finishing C keeps the round-robin path
    // between A and B only.
    // Safety: the boot path has exclusive access while interrupts are off.
    unsafe {
        let _ = (*scheduler()).finish(TASK_C);
    }

    let a_top = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_A.0).cast::<u8>()) };
    let b_top = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_B.0).cast::<u8>()) };

    let a_context = core::ptr::addr_of_mut!(CONTEXT_A);
    let b_context = core::ptr::addr_of_mut!(CONTEXT_B);

    if let Err(reason) = context::prepare(a_context, a_top, task_a_entry) {
        unsafe {
            crate::serial::write_string("[SCHED] Task A context failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    if let Err(reason) = context::prepare(b_context, b_top, task_b_entry) {
        unsafe {
            crate::serial::write_string("[SCHED] Task B context failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[SCHED] Context switch test started.");

        // Safety: interrupts are disabled and both task contexts are ready.
        context::switch(
            core::ptr::addr_of_mut!(BOOT_CONTEXT),
            core::ptr::addr_of!(CONTEXT_A),
        );
    }

    let order_ok = order_matches(&[TASK_A, TASK_B, TASK_A, TASK_B]);
    let count = SWITCH_COUNT.load(Ordering::SeqCst);
    let failed = SWITCH_FAILED.load(Ordering::SeqCst) != 0;

    unsafe {
        crate::serial::write_string("[SCHED] Switch order:");
        report_order();
        crate::serial::write_line("");

        crate::serial::write_string("[SCHED] Context switches: ");
        crate::write_number(count);
        crate::serial::write_line("");
    }

    if failed || !order_ok || count != 4 {
        unsafe {
            crate::serial::write_line("[SCHED] Context switch test FAILED.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[SCHED] Context switch test passed.");
    }

    true
}

/// Returns true when the first entries of the selection log match the order.
fn order_prefix_matches(expected: &[TaskId]) -> bool {
    expected
        .iter()
        .enumerate()
        .all(|(index, id)| ORDER[index].load(Ordering::SeqCst) == u64::from(*id))
}

/// Sets the current preemption task from one context pointer.
fn set_preempt_current(context: *mut Context) {
    let id = if context == core::ptr::addr_of_mut!(CONTEXT_A) {
        TASK_A
    } else {
        TASK_B
    };

    PREEMPT_CONTEXT.store(context as usize as u64, Ordering::SeqCst);
    PREEMPT_TASK.store(u64::from(id), Ordering::SeqCst);
}

/// Aborts the preemption test before interrupts start.
fn preempt_abort(from: *mut Context, reason: &'static str) -> ! {
    unsafe {
        crate::serial::write_string("[SCHED] Preemption FAILED: ");
        crate::serial::write_line(reason);

        PREEMPT_FAILED.store(1, Ordering::SeqCst);

        context::switch(from, core::ptr::addr_of!(BOOT_CONTEXT));
    }

    loop {
        core::hint::spin_loop();
    }
}

/// Routes a legacy kernel-scheduler timer tick to kernel preemption.
///
/// The concurrent user scheduler uses `user_sched::prepare_timer_tick` and
/// `finish_timer_tick` directly from the timer handler.
pub fn preempt_interrupt(selected: Option<TaskId>) {
    preempt(selected);
}

/// Switches to another task from the timer interrupt.
///
/// The handler already sent end-of-interrupt. The interrupted task resumes when
/// another timer tick selects it again.
pub fn preempt(selected: Option<TaskId>) {
    let from = PREEMPT_CONTEXT.load(Ordering::SeqCst) as usize as *mut Context;

    if from.is_null() {
        return;
    }

    if PREEMPT_SWITCHES.load(Ordering::SeqCst) >= PREEMPT_LIMIT {
        // Safety: the test is complete. Finish both tasks and resume boot.
        unsafe {
            let _ = (*scheduler()).finish(TASK_A);
            let _ = (*scheduler()).finish(TASK_B);

            crate::serial::write_line("[SCHED] Preemption limit reached; returning to boot.");

            context::switch(from, core::ptr::addr_of!(BOOT_CONTEXT));
        }

        return;
    }

    let current = PREEMPT_TASK.load(Ordering::SeqCst) as TaskId;
    let next = match selected {
        Some(id) => id,
        None => {
            PREEMPT_FAILED.store(1, Ordering::SeqCst);

            // Safety: the test cannot continue. Return to boot.
            unsafe {
                context::switch(from, core::ptr::addr_of!(BOOT_CONTEXT));
            }

            return;
        }
    };

    if next == current {
        return;
    }

    let to = match next {
        TASK_A => core::ptr::addr_of!(CONTEXT_A),
        TASK_B => core::ptr::addr_of!(CONTEXT_B),
        _ => {
            PREEMPT_FAILED.store(1, Ordering::SeqCst);

            // Safety: the test cannot continue. Return to boot.
            unsafe {
                context::switch(from, core::ptr::addr_of!(BOOT_CONTEXT));
            }

            return;
        }
    };

    PREEMPT_SWITCHES.fetch_add(1, Ordering::SeqCst);

    // Safety: both contexts are live and the interrupt gate cleared IF.
    unsafe {
        context::switch(from, to);
    }

    // This task is current again after the interrupting task gave control back.
    set_preempt_current(from);
}

/// Task A entry for the preemption test.
extern "C" fn preempt_a_entry() -> ! {
    let a_context = core::ptr::addr_of_mut!(CONTEXT_A);
    let b_context = core::ptr::addr_of!(CONTEXT_B);

    // Safety: interrupts are off and the scheduler holds A as running.
    if unsafe { (*scheduler()).tick() } != Some(TASK_B) {
        preempt_abort(a_context, "task A did not select B");
    }

    // Safety: both contexts are prepared. This switch makes B resumable.
    unsafe {
        context::switch(a_context, b_context);
    }

    preempt_loop(TASK_A, a_context)
}

/// Task B entry for the preemption test.
extern "C" fn preempt_b_entry() -> ! {
    let b_context = core::ptr::addr_of_mut!(CONTEXT_B);
    let a_context = core::ptr::addr_of!(CONTEXT_A);

    // Safety: interrupts are off and the scheduler holds B as running.
    if unsafe { (*scheduler()).tick() } != Some(TASK_A) {
        preempt_abort(b_context, "task B did not select A");
    }

    // Safety: both contexts are prepared. This switch makes A resumable.
    unsafe {
        context::switch(b_context, a_context);
    }

    preempt_loop(TASK_B, b_context)
}

/// Runs the preemptible loop for one task until the test returns to boot.
fn preempt_loop(id: TaskId, context: *mut Context) -> ! {
    set_preempt_current(context);

    let tsc_hz = super::arch::x86_64::interrupts::tsc_frequency_hz();
    let start = super::arch::x86_64::interrupts::read_tsc();
    let budget = if tsc_hz == 0 { 3_000_000_000 } else { tsc_hz };

    // Safety: the task context is live and the timer gate is installed.
    unsafe {
        asm!("sti", options(nomem, nostack));
    }

    let mut iterations = 0u64;

    loop {
        iterations = iterations.wrapping_add(1);

        match id {
            TASK_A => {
                PREEMPT_LOOPS_A.fetch_add(1, Ordering::SeqCst);
            }
            _ => {
                PREEMPT_LOOPS_B.fetch_add(1, Ordering::SeqCst);
            }
        }

        // Prove syscall entry while timer preemption can arrive between calls.
        if iterations & 0xff == 0 {
            // Safety: main installs the syscall gate before this test.
            let result = unsafe { syscall::invoke(SYS_ADD, u64::from(id), 7, 0) };

            PREEMPT_SYSCALLS.fetch_add(1, Ordering::SeqCst);

            if result != u64::from(id) + 7 {
                PREEMPT_FAILED.store(1, Ordering::SeqCst);
            }
        }

        if PREEMPT_FAILED.load(Ordering::SeqCst) != 0 {
            break;
        }

        if super::arch::x86_64::interrupts::read_tsc().wrapping_sub(start) > budget {
            PREEMPT_FAILED.store(1, Ordering::SeqCst);
            break;
        }
    }

    // Safety: the loop is over. Disable interrupts before the last switch.
    unsafe {
        asm!("cli", options(nomem, nostack));

        context::switch(context, core::ptr::addr_of!(BOOT_CONTEXT));
    }

    loop {
        core::hint::spin_loop();
    }
}

/// Runs the interrupt-driven preemption test.
fn run_preempt_test() -> bool {
    reset_counters();

    PREEMPT_SWITCHES.store(0, Ordering::SeqCst);
    PREEMPT_FAILED.store(0, Ordering::SeqCst);
    PREEMPT_CONTEXT.store(0, Ordering::SeqCst);
    PREEMPT_TASK.store(0, Ordering::SeqCst);
    PREEMPT_LOOPS_A.store(0, Ordering::SeqCst);
    PREEMPT_LOOPS_B.store(0, Ordering::SeqCst);
    PREEMPT_SYSCALLS.store(0, Ordering::SeqCst);

    if let Err(reason) = setup_tasks() {
        unsafe {
            crate::serial::write_string("[SCHED] Preemption task setup failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    // The preemption test uses two tasks.
    // Safety: the boot path has exclusive access while interrupts are off.
    unsafe {
        let _ = (*scheduler()).finish(TASK_C);
    }

    let a_top = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_A.0).cast::<u8>()) };
    let b_top = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_B.0).cast::<u8>()) };

    let a_context = core::ptr::addr_of_mut!(CONTEXT_A);
    let b_context = core::ptr::addr_of_mut!(CONTEXT_B);

    if let Err(reason) = context::prepare(a_context, a_top, preempt_a_entry) {
        unsafe {
            crate::serial::write_string("[SCHED] Task A preempt context failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    if let Err(reason) = context::prepare(b_context, b_top, preempt_b_entry) {
        unsafe {
            crate::serial::write_string("[SCHED] Task B preempt context failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    if let Err(reason) = super::arch::x86_64::interrupts::start_scheduler_tick() {
        unsafe {
            crate::serial::write_string("[SCHED] Preemption tick start failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[SCHED] Interrupt-driven preemption test started.");

        // Safety: interrupts are off and both task contexts are ready.
        context::switch(
            core::ptr::addr_of_mut!(BOOT_CONTEXT),
            core::ptr::addr_of!(CONTEXT_A),
        );
    }

    // The boot context resumes here after the last timer tick.
    // Safety: leave the test with interrupts disabled.
    unsafe {
        asm!("cli", options(nomem, nostack));
    }

    super::arch::x86_64::interrupts::stop_scheduler_tick();

    // Preemption ends with the test. The later tick window must not switch
    // tasks from a stale context pointer.
    PREEMPT_CONTEXT.store(0, Ordering::SeqCst);
    PREEMPT_TASK.store(0, Ordering::SeqCst);

    let switches = PREEMPT_SWITCHES.load(Ordering::SeqCst);
    let failed = PREEMPT_FAILED.load(Ordering::SeqCst) != 0;
    let loops_a = PREEMPT_LOOPS_A.load(Ordering::SeqCst);
    let loops_b = PREEMPT_LOOPS_B.load(Ordering::SeqCst);
    let syscalls = PREEMPT_SYSCALLS.load(Ordering::SeqCst);

    let expected = [
        TASK_B, TASK_A, TASK_B, TASK_A, TASK_B, TASK_A, TASK_B, TASK_A,
    ];
    let order_ok = order_prefix_matches(&expected);

    unsafe {
        crate::serial::write_string("[SCHED] Preemption order:");
        report_order();
        crate::serial::write_line("");

        crate::serial::write_string("[SCHED] Preemptions: ");
        crate::write_number(switches);
        crate::serial::write_line("");

        crate::serial::write_string("[SCHED] Task loops: A ");
        crate::write_number(loops_a);
        crate::serial::write_string(", B ");
        crate::write_number(loops_b);
        crate::serial::write_line("");

        crate::serial::write_string("[SYSCALL] Syscalls under preemption: ");
        crate::write_number(syscalls);
        crate::serial::write_line("");
    }

    if failed
        || switches != PREEMPT_LIMIT
        || !order_ok
        || loops_a == 0
        || loops_b == 0
        || syscalls == 0
    {
        unsafe {
            crate::serial::write_line("[SCHED] Interrupt-driven preemption test FAILED.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[SCHED] Interrupt-driven preemption test passed.");
    }

    true
}

/// Saved boot context that `SYS_EXIT` resumes.
static mut USER_RETURN_CONTEXT: Context = Context::new();

/// Kernel context that enters ring 3.
static mut USER_ENTRY_CONTEXT: Context = Context::new();

/// Scratch context for the syscall stack that `SYS_EXIT` abandons.
static mut USER_SYSCALL_CONTEXT: Context = Context::new();

/// Exit code from the ring-3 program, or `u64::MAX` before the exit call.
static USER_EXIT_CODE: AtomicU64 = AtomicU64::new(u64::MAX);

/// Context that `SYS_EXIT` resumes.
static USER_RETURN_TARGET: AtomicU64 = AtomicU64::new(0);

/// Kernel CR3 saved when the process address space is entered.
static PROCESS_KERNEL_CR3: AtomicU64 = AtomicU64::new(0);

/// Saved boot context for the process test.
static mut PROCESS_RETURN_CONTEXT: Context = Context::new();

/// Kernel context that enters the process address space.
static mut PROCESS_ENTRY_CONTEXT: Context = Context::new();

/// Root loaded for the current user run.
static RUN_ROOT: AtomicU64 = AtomicU64::new(0);

/// Entry point for the current user run.
static RUN_ENTRY: AtomicU64 = AtomicU64::new(0);

/// Initial stack pointer for the current user run.
static RUN_STACK_TOP: AtomicU64 = AtomicU64::new(0);

/// Number of loader and isolation checks that passed.
static LOADER_CHECKS: AtomicU64 = AtomicU64::new(0);

/// Resumes the saved boot context after a ring-3 exit.
///
/// Called from the syscall handler. The handler runs on the TSS ring-0 stack;
/// this switch abandons that stack and returns to the boot context saved by
/// [`run_user_test`].
pub fn user_exit(code: u64) -> ! {
    if crate::user_sched::active() {
        crate::user_sched::exit_current(code);
    }

    USER_EXIT_CODE.store(code, Ordering::SeqCst);
    crate::process::record_exit(code);
    leave_user()
}

/// Kernel entry that drops to ring 3.
extern "C" fn user_entry() -> ! {
    // Safety: the user window is mapped and the GDT has ring-3 segments.
    unsafe { crate::arch::x86_64::user::enter_user() }
}

/// Leaves ring 3 and resumes the saved kernel context.
///
/// Shared by the exit syscall and the controlled user-fault path. The caller
/// runs on the TSS ring-0 stack; the switch abandons that stack.
pub fn leave_user() -> ! {
    let target = USER_RETURN_TARGET.load(Ordering::SeqCst) as usize as *const Context;

    if target.is_null() {
        unsafe {
            crate::serial::write_line("[PROCESS] No kernel return target.");
        }

        crate::halt();
    }

    let kernel_cr3 = PROCESS_KERNEL_CR3.load(Ordering::SeqCst);

    if kernel_cr3 != 0 {
        // Safety: the saved value was the active kernel root before entry.
        unsafe {
            crate::arch::x86_64::process::restore(kernel_cr3);
        }
    }

    // Safety: interrupts are disabled and FPU initialization succeeded. The
    // boot context must not inherit the exiting task's x87/SSE register state.
    unsafe {
        crate::arch::x86_64::fpu::reset_current();
    }

    // Safety: the boot context is live and the interrupted stack is abandoned.
    unsafe {
        context::switch(core::ptr::addr_of_mut!(USER_SYSCALL_CONTEXT), target);
    }

    loop {
        core::hint::spin_loop();
    }
}

/// Handles an exception raised by a loaded user process.
///
/// The fault is recorded against the process, the kernel root returns, and the
/// boot test resumes. Kernel-originated faults never take this path.
pub fn user_fault(vector: u64, error: u64, instruction_pointer: u64, address: u64) -> ! {
    if crate::user_sched::active() {
        crate::user_sched::fault_current(vector, error, instruction_pointer, address);
    }

    unsafe {
        crate::serial::write_line("");
        crate::serial::write_line("[ISOLATION] Controlled user fault.");
    }

    unsafe {
        crate::serial::write_string("[ISOLATION] Vector: ");
        crate::write_hex_u64(vector);
        crate::serial::write_string(", error: ");
        crate::write_hex_u64(error);
        crate::serial::write_string(", address: ");
        crate::write_hex_u64(address);
        crate::serial::write_string(", RIP: ");
        crate::write_hex_u64(instruction_pointer);
        crate::serial::write_line("");
    }

    let status = crate::process::record_fault(vector, error, address, instruction_pointer)
        .unwrap_or(u64::MAX);

    USER_EXIT_CODE.store(status, Ordering::SeqCst);

    leave_user()
}

/// Kernel entry that loads one process root and drops to ring 3.
extern "C" fn process_entry() -> ! {
    let root = RUN_ROOT.load(Ordering::SeqCst);
    let entry = RUN_ENTRY.load(Ordering::SeqCst);
    let stack_top = RUN_STACK_TOP.load(Ordering::SeqCst);

    if root == 0 || entry == 0 || stack_top == 0 {
        unsafe {
            crate::serial::write_line("[PROCESS] Run context is incomplete.");
        }

        crate::halt();
    }

    // Safety: the root shares the kernel mappings and owns the user pages.
    let old = unsafe { crate::arch::x86_64::process::enter(root) };

    PROCESS_KERNEL_CR3.store(old, Ordering::SeqCst);

    // Safety: the loader verified the entry mapping and the stack.
    unsafe { crate::arch::x86_64::user::enter_user_at(entry, stack_top) }
}

/// Reports one failed loader or isolation check.
fn loader_failure(reason: &'static str) -> bool {
    unsafe {
        crate::serial::write_string("[LOADER] Check FAILED: ");
        crate::serial::write_line(reason);
    }

    false
}

/// Runs one loaded process as a fresh user task.
///
/// The scheduler holds one user task. The kernel switches to it, the entry
/// code loads the process root, and ring-3 code runs on the private pages.
/// `SYS_EXIT` or a controlled user fault restores the kernel root and returns
/// to boot. The task and the process state are checked after the return.
fn run_loaded_process(
    pid: u64,
    entry: u64,
    user_stack_top: u64,
    expected_status: u64,
    expected_state: crate::process::ProcessState,
) -> bool {
    let Some(space) = crate::process::space(pid) else {
        return loader_failure("a process has no address space");
    };

    // Safety: the boot path replaces the scheduler with interrupts off.
    unsafe {
        scheduler().write(Scheduler::new());
    }

    if let Err(error) = crate::process::mark_ready(pid, PROCESS_TASK) {
        unsafe {
            crate::serial::write_string("[PROCESS] Mark ready failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    // Safety: the pointer is valid and the boot path has exclusive access.
    let sched = unsafe { &mut *scheduler() };

    if let Err(error) = sched.add_user(PROCESS_TASK, user_stack_top) {
        unsafe {
            crate::serial::write_string("[PROCESS] Task add failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    if let Err(error) = sched.start(PROCESS_TASK) {
        unsafe {
            crate::serial::write_string("[PROCESS] Task start failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    if task_kind(sched, PROCESS_TASK) != Some(TaskKind::User) {
        return loader_failure("the process task is not a user task");
    }

    if let Err(error) = crate::process::begin(pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Begin failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    RUN_ROOT.store(space.root(), Ordering::SeqCst);
    RUN_ENTRY.store(entry, Ordering::SeqCst);
    RUN_STACK_TOP.store(user_stack_top, Ordering::SeqCst);
    USER_EXIT_CODE.store(u64::MAX, Ordering::SeqCst);
    USER_RETURN_TARGET.store(
        core::ptr::addr_of!(PROCESS_RETURN_CONTEXT) as usize as u64,
        Ordering::SeqCst,
    );
    PROCESS_KERNEL_CR3.store(0, Ordering::SeqCst);

    let kernel_stack = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_C.0).cast::<u8>()) };

    if let Err(reason) = context::prepare(
        core::ptr::addr_of_mut!(PROCESS_ENTRY_CONTEXT),
        kernel_stack,
        process_entry,
    ) {
        unsafe {
            crate::serial::write_string("[PROCESS] Entry context failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    unsafe {
        crate::serial::write_string("[PROCESS] PID ");
        crate::write_number(pid);
        crate::serial::write_string(" entered ring 3 at ");
        crate::write_hex_u64(entry);
        crate::serial::write_line("");

        // Safety: the process root and entry context are ready.
        context::switch(
            core::ptr::addr_of_mut!(PROCESS_RETURN_CONTEXT),
            core::ptr::addr_of!(PROCESS_ENTRY_CONTEXT),
        );
    }

    let code = USER_EXIT_CODE.load(Ordering::SeqCst);
    let finished = unsafe { (*scheduler()).finish(PROCESS_TASK) };
    let task_finished = unsafe { task_state(&*scheduler(), PROCESS_TASK) } == TaskState::Finished;
    let state = crate::process::state(pid);
    let kernel_active = crate::arch::x86_64::process::kernel_root_active();

    unsafe {
        crate::serial::write_string("[PROCESS] PID ");
        crate::write_number(pid);
        crate::serial::write_string(" status ");
        crate::write_number(code);
        crate::serial::write_string(", state ");
        crate::serial::write_line(match state {
            crate::process::ProcessState::Exited => "Exited",
            crate::process::ProcessState::Faulted => "Faulted",
            _ => "other",
        });

        crate::serial::write_string("[PROCESS] Kernel root active: ");
        crate::serial::write_line(if kernel_active { "yes" } else { "no" });
    }

    if code != expected_status
        || state != expected_state
        || !task_finished
        || finished.is_err()
        || !kernel_active
    {
        return loader_failure("a process did not finish with the expected status");
    }

    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    true
}

/// Static address space for the loader operation test, kept out of the kernel
/// stack because the frame-capacity list is tens of kilobytes.
static mut OPERATIONS_SPACE: crate::arch::x86_64::process::AddressSpace =
    crate::arch::x86_64::process::AddressSpace::EMPTY;

/// Creates four independent processes, runs them, and proves frame release.
///
/// The four images use different virtual bases. Two of them fault on purpose:
/// one touches another process's base, one touches the kernel image, and one
/// writes to its own read-only code page. The kernel must continue after each
/// fault and must release every process-owned frame.
fn run_loader_tests() -> bool {
    let before = crate::process::allocated_frames();

    // Exercise the reusable address-space operations on one temporary space.
    // This space never runs a program.
    let operations = unsafe { &mut *core::ptr::addr_of_mut!(OPERATIONS_SPACE) };
    if let Err(error) = crate::arch::x86_64::process::initialize(operations) {
        unsafe {
            crate::serial::write_string("[PROCESS] Operations space failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    let operations_address = crate::arch::x86_64::process::USER_WINDOW_BASE + 0x03f0_0000;
    let operations_frame = match operations.map_new_page(
        operations_address,
        crate::arch::x86_64::process::UserPermissions::READ_WRITE,
    ) {
        Ok(frame) => frame,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[PROCESS] Operations map failed: ");
                crate::serial::write_line(error.description());
            }

            let _ = operations.destroy();
            return false;
        }
    };

    let map_ok = operations
        .translate(operations_address)
        .is_some_and(|(frame, permissions)| {
            frame == operations_frame && permissions.writable && !permissions.executable
        });

    let protect_ok = operations
        .protect(
            operations_address,
            crate::arch::x86_64::process::UserPermissions {
                writable: false,
                executable: true,
            },
        )
        .is_ok()
        && operations
            .translate(operations_address)
            .is_some_and(|(_, permissions)| !permissions.writable && permissions.executable);

    let unmap_ok = operations.unmap(operations_address).ok() == Some(operations_frame)
        && operations.translate(operations_address).is_none();

    let release_ok = operations.user_frames() == 0 && operations.destroy().is_ok();

    if !map_ok || !protect_ok || !unmap_ok || !release_ok {
        return loader_failure("the reusable address-space operations failed");
    }

    if crate::process::allocated_frames() != before {
        return loader_failure("the address-space operation test leaked frames");
    }

    unsafe {
        crate::serial::write_line("[PROCESS] Address-space map, protect and unmap passed.");
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    unsafe {
        crate::serial::write_string("[LOADER] Frames before processes: ");
        crate::write_number(before as u64);
        crate::serial::write_line("");
    }

    if let Err(reason) = crate::user_images::prepare() {
        unsafe {
            crate::serial::write_string("[LOADER] Image build failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    let Some(image_a) = crate::user_images::image(0) else {
        return loader_failure("program A is missing");
    };
    let Some(image_b) = crate::user_images::image(1) else {
        return loader_failure("program B is missing");
    };
    let Some(image_c) = crate::user_images::image(2) else {
        return loader_failure("program C is missing");
    };
    let Some(image_d) = crate::user_images::image(3) else {
        return loader_failure("program D is missing");
    };

    let (handle_a, loaded_a) = match crate::process::create(image_a) {
        Ok(created) => created,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[LOADER] Program A load failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };
    let (handle_b, loaded_b) = match crate::process::create(image_b) {
        Ok(created) => created,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[LOADER] Program B load failed: ");
                crate::serial::write_line(error.description());
            }

            let _ = crate::process::destroy(handle_a.pid);
            return false;
        }
    };
    let (handle_c, loaded_c) = match crate::process::create(image_c) {
        Ok(created) => created,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[LOADER] Program C load failed: ");
                crate::serial::write_line(error.description());
            }

            let _ = crate::process::destroy(handle_a.pid);
            let _ = crate::process::destroy(handle_b.pid);
            return false;
        }
    };
    let (handle_d, loaded_d) = match crate::process::create(image_d) {
        Ok(created) => created,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[LOADER] Program D load failed: ");
                crate::serial::write_line(error.description());
            }

            let _ = crate::process::destroy(handle_a.pid);
            let _ = crate::process::destroy(handle_b.pid);
            let _ = crate::process::destroy(handle_c.pid);
            return false;
        }
    };

    unsafe {
        crate::serial::write_line("[LOADER] ELF64 images validated and mapped: 4.");
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    // Permission and isolation checks before any program runs.
    let Some(space_a) = crate::process::space(handle_a.pid) else {
        return loader_failure("program A has no space");
    };
    let Some(space_b) = crate::process::space(handle_b.pid) else {
        return loader_failure("program B has no space");
    };

    let Some((frame_a, perms_a)) = space_a.translate(loaded_a.entry & !0xfff) else {
        return loader_failure("the program A entry is not mapped");
    };
    let Some((frame_b, perms_b)) = space_b.translate(loaded_b.entry & !0xfff) else {
        return loader_failure("the program B entry is not mapped");
    };

    if frame_a == frame_b {
        return loader_failure("two processes share one entry frame");
    }

    if !perms_a.executable || perms_a.writable || !perms_b.executable || perms_b.writable {
        return loader_failure("a code page is not read-only and executable");
    }

    let Some((_, stack_perms)) = space_a.translate(
        crate::arch::x86_64::process::USER_STACK_TOP - crate::arch::x86_64::process::PAGE_BYTES,
    ) else {
        return loader_failure("the user stack is not mapped");
    };

    if !stack_perms.writable || stack_perms.executable {
        return loader_failure("the stack is not writable and non-executable");
    }

    if space_a
        .translate(crate::user_images::PROGRAM_B_BASE & !0xfff)
        .is_some()
        || space_b
            .translate(crate::user_images::PROGRAM_A_BASE & !0xfff)
            .is_some()
    {
        return loader_failure("a process can translate another process's base");
    }

    unsafe {
        crate::serial::write_line(
            "[ISOLATION] Private code frames differ and cross-process bases are unmapped.",
        );
        crate::serial::write_line(
            "[ISOLATION] Code pages are read-only and executable; stacks are non-executable.",
        );
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    if !run_loaded_process(
        handle_a.pid,
        loaded_a.entry,
        loaded_a.stack_top,
        7,
        crate::process::ProcessState::Exited,
    ) {
        return false;
    }

    if !run_loaded_process(
        handle_b.pid,
        loaded_b.entry,
        loaded_b.stack_top,
        nova_process::FAULT_EXIT_BASE | 14,
        crate::process::ProcessState::Faulted,
    ) {
        return false;
    }

    if crate::process::last_fault_vector() != 14
        || crate::process::last_fault_address() != crate::user_images::PROGRAM_A_BASE
    {
        return loader_failure("program B did not fault on program A's base");
    }

    unsafe {
        crate::serial::write_string("[ISOLATION] PID ");
        crate::write_number(handle_b.pid);
        crate::serial::write_string(" could not read PID ");
        crate::write_number(handle_a.pid);
        crate::serial::write_line("'s memory.");
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    if !run_loaded_process(
        handle_c.pid,
        loaded_c.entry,
        loaded_c.stack_top,
        nova_process::FAULT_EXIT_BASE | 14,
        crate::process::ProcessState::Faulted,
    ) {
        return false;
    }

    if crate::process::last_fault_address() != 0xffff_ffff_8000_0000
        || crate::process::last_fault_error() & 4 == 0
    {
        return loader_failure("program C did not fault on the kernel image");
    }

    unsafe {
        crate::serial::write_line(
            "[ISOLATION] User code cannot read the supervisor-only kernel image.",
        );
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    if !run_loaded_process(
        handle_d.pid,
        loaded_d.entry,
        loaded_d.stack_top,
        nova_process::FAULT_EXIT_BASE | 14,
        crate::process::ProcessState::Faulted,
    ) {
        return false;
    }

    if crate::process::last_fault_address() != crate::user_images::PROGRAM_D_BASE
        || crate::process::last_fault_error() & 2 == 0
    {
        return loader_failure("program D did not fault on a code write");
    }

    unsafe {
        crate::serial::write_line("[ISOLATION] A write to the read-only code page was rejected.");
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    if let Err(error) = crate::process::destroy(handle_c.pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Destroy C failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    if let Err(error) = crate::process::destroy(handle_d.pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Destroy D failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    // Cross-process writes must fail even though both spaces are live.
    // D is gone, so A, B and C leave one table slot for each write test.
    let Some(image_w) = crate::user_images::image(8) else {
        return loader_failure("the cross-process write program is missing");
    };

    let (handle_w, loaded_w) = match crate::process::create(image_w) {
        Ok(created) => created,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[LOADER] Program W load failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    if !run_loaded_process(
        handle_w.pid,
        loaded_w.entry,
        loaded_w.stack_top,
        nova_process::FAULT_EXIT_BASE | 14,
        crate::process::ProcessState::Faulted,
    ) {
        return false;
    }

    if crate::process::last_fault_address() != crate::user_images::PROGRAM_A_BASE
        || crate::process::last_fault_error() & 2 == 0
        || crate::process::last_fault_error() & 4 == 0
    {
        return loader_failure("a cross-process write to A was not rejected");
    }

    if let Err(error) = crate::process::destroy(handle_w.pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Destroy W failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    let Some(image_v) = crate::user_images::image(9) else {
        return loader_failure("the second cross-process write program is missing");
    };

    let (handle_v, loaded_v) = match crate::process::create(image_v) {
        Ok(created) => created,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[LOADER] Program V load failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    if !run_loaded_process(
        handle_v.pid,
        loaded_v.entry,
        loaded_v.stack_top,
        nova_process::FAULT_EXIT_BASE | 14,
        crate::process::ProcessState::Faulted,
    ) {
        return false;
    }

    if crate::process::last_fault_address() != crate::user_images::PROGRAM_B_BASE
        || crate::process::last_fault_error() & 2 == 0
        || crate::process::last_fault_error() & 4 == 0
    {
        return loader_failure("a cross-process write to B was not rejected");
    }

    if let Err(error) = crate::process::destroy(handle_v.pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Destroy V failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    // A and B stayed loaded for the write attempts. They are destroyed only
    // after both attempts are recorded.
    if let Err(error) = crate::process::destroy(handle_a.pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Destroy A failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    if let Err(error) = crate::process::destroy(handle_b.pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Destroy B failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[ISOLATION] Cross-process writes were rejected.");
    }
    LOADER_CHECKS.fetch_add(2, Ordering::SeqCst);

    // A user invalid opcode must be contained like a page fault.
    let Some(image_g) = crate::user_images::image(6) else {
        return loader_failure("the invalid-instruction program is missing");
    };

    let (handle_g, loaded_g) = match crate::process::create(image_g) {
        Ok(created) => created,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[LOADER] Program G load failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    if !run_loaded_process(
        handle_g.pid,
        loaded_g.entry,
        loaded_g.stack_top,
        nova_process::FAULT_EXIT_BASE | 6,
        crate::process::ProcessState::Faulted,
    ) {
        return false;
    }

    if crate::process::last_fault_vector() != 6 {
        return loader_failure("the invalid instruction did not fault");
    }

    if let Err(error) = crate::process::destroy(handle_g.pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Destroy G failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[ISOLATION] Invalid user instruction terminated the process.");
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    // Execution from the non-executable stack must fault.
    let Some(image_h) = crate::user_images::image(7) else {
        return loader_failure("the stack-execution program is missing");
    };

    let (handle_h, loaded_h) = match crate::process::create(image_h) {
        Ok(created) => created,
        Err(error) => {
            unsafe {
                crate::serial::write_string("[LOADER] Program H load failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }
    };

    if !run_loaded_process(
        handle_h.pid,
        loaded_h.entry,
        loaded_h.stack_top,
        nova_process::FAULT_EXIT_BASE | 14,
        crate::process::ProcessState::Faulted,
    ) {
        return false;
    }

    if crate::process::last_fault_address() != crate::arch::x86_64::process::USER_STACK_TOP - 16
        || crate::process::last_fault_error() & 16 == 0
    {
        return loader_failure("the non-executable stack did not reject execution");
    }

    if let Err(error) = crate::process::destroy(handle_h.pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Destroy H failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    unsafe {
        crate::serial::write_line(
            "[ISOLATION] Execution from the non-executable stack was rejected.",
        );
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    // A malformed image must fail before it runs and leave no frames behind.
    let bad_image = [0u8; 128];
    let before_bad = crate::process::allocated_frames();

    let rejected = matches!(
        crate::process::create(&bad_image),
        Err(crate::process::CreateError::Load(
            crate::arch::x86_64::loader::LoadError::Elf(nova_elf::ElfError::BadMagic)
        ))
    );

    if !rejected || crate::process::allocated_frames() != before_bad {
        return loader_failure("the malformed image was not rejected cleanly");
    }

    unsafe {
        crate::serial::write_line("[LOADER] Malformed ELF64 image rejected; no frames remain.");
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    // A valid image that is too large must fail during mapping and leave no
    // frames behind. The loader tracks each page, so `create` can clean up a
    // partial load.
    let Some(image_e) = crate::user_images::image(4) else {
        return loader_failure("the oversized image is missing");
    };

    let partial_clean = matches!(
        crate::process::create(image_e),
        Err(crate::process::CreateError::Load(
            crate::arch::x86_64::loader::LoadError::Space(
                crate::arch::x86_64::process::SpaceError::FrameCapacity
            )
        ))
    );

    if !partial_clean {
        return loader_failure("the oversized image did not fail cleanly");
    }

    let after = crate::process::allocated_frames();

    unsafe {
        crate::serial::write_string("[PROCESS] Frames after processes: ");
        crate::write_number(after as u64);
        crate::serial::write_line("");
    }

    if after != before || crate::process::live_count() != 0 {
        return loader_failure("process frames or records leaked");
    }

    unsafe {
        crate::serial::write_line("[PROCESS] All process frames were reclaimed.");
    }
    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    // Repeat a complete create, run and destroy cycle. The freed frames must
    // come back on every cycle, so the allocator count returns to its start.
    let Some(image_f) = crate::user_images::image(5) else {
        return loader_failure("the repeated-cycle program is missing");
    };

    for cycle in 0..3u64 {
        let (handle, loaded) = match crate::process::create(image_f) {
            Ok(created) => created,
            Err(error) => {
                unsafe {
                    crate::serial::write_string("[PROCESS] Cycle create failed: ");
                    crate::serial::write_line(error.description());
                }

                return false;
            }
        };

        if !run_loaded_process(
            handle.pid,
            loaded.entry,
            loaded.stack_top,
            7,
            crate::process::ProcessState::Exited,
        ) {
            return false;
        }

        if let Err(error) = crate::process::destroy(handle.pid) {
            unsafe {
                crate::serial::write_string("[PROCESS] Cycle destroy failed: ");
                crate::serial::write_line(error.description());
            }

            return false;
        }

        if crate::process::allocated_frames() != before {
            return loader_failure("a repeated process cycle leaked frames");
        }

        unsafe {
            crate::serial::write_string("[PROCESS] Repeated lifecycle cycle ");
            crate::write_number(cycle + 1);
            crate::serial::write_line(" reclaimed all frames.");
        }
    }

    LOADER_CHECKS.fetch_add(1, Ordering::SeqCst);

    unsafe {
        crate::serial::write_line("[PROCESS] Repeated lifecycle cycles passed.");
        crate::serial::write_line(
            "[LOADER] Loader, syscall, lifecycle and isolation tests passed.",
        );
    }

    true
}

/// Runs the ring-3 test.
///
/// The kernel prepares a context that executes `iretq` into user mode, then
/// switches to it. The user program checks two syscall results and exits with
/// code 7. `SYS_EXIT` switches back to the boot context, which checks the
/// code.
fn run_user_test() -> bool {
    USER_EXIT_CODE.store(u64::MAX, Ordering::SeqCst);
    USER_RETURN_TARGET.store(
        core::ptr::addr_of!(USER_RETURN_CONTEXT) as usize as u64,
        Ordering::SeqCst,
    );
    PROCESS_KERNEL_CR3.store(0, Ordering::SeqCst);

    if let Err(reason) = crate::arch::x86_64::user::copy_program() {
        unsafe {
            crate::serial::write_string("[USER] User program copy failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    // The K4.10 window starts writable so the kernel can copy the program.
    // Make the code page read-only before ring 3, so the fixed program also
    // obeys write-xor-execute.
    if let Err(error) = crate::arch::x86_64::process::protect_active(
        crate::arch::x86_64::paging::layout::USER_CODE_BASE,
    ) {
        unsafe {
            crate::serial::write_string("[USER] Code protection failed: ");
            crate::serial::write_line(error.description());
        }

        return false;
    }

    let stack_top = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_C.0).cast::<u8>()) };

    if let Err(reason) = context::prepare(
        core::ptr::addr_of_mut!(USER_ENTRY_CONTEXT),
        stack_top,
        user_entry,
    ) {
        unsafe {
            crate::serial::write_string("[USER] User entry context failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[USER] Ring-3 test started.");

        // Safety: the user pages and segments are ready.
        context::switch(
            core::ptr::addr_of_mut!(USER_RETURN_CONTEXT),
            core::ptr::addr_of!(USER_ENTRY_CONTEXT),
        );
    }

    let code = USER_EXIT_CODE.load(Ordering::SeqCst);

    unsafe {
        crate::serial::write_string("[USER] Exit code: ");
        crate::write_number(code);
        crate::serial::write_line("");
    }

    if code != 7 {
        unsafe {
            crate::serial::write_line("[USER] Ring-3 test FAILED.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[USER] Ring-3 test passed.");
    }

    true
}

/// Runs the direct syscall entry checks with interrupts disabled.
fn run_syscall_test() -> bool {
    let calls_before = syscall::SYSCALL_CALLS.load(Ordering::SeqCst);
    let errors_before = syscall::SYSCALL_ERRORS.load(Ordering::SeqCst);

    // Safety: main installs the syscall gate before the scheduler test runs.
    let ping = unsafe { syscall::invoke(SYS_PING, 0, 0, 0) };
    let add = unsafe { syscall::invoke(SYS_ADD, 40, 2, 0) };
    let version = unsafe { syscall::invoke(SYS_VERSION, 0, 0, 0) };
    let invalid = unsafe { syscall::invoke(99, 0, 0, 0) };

    let calls = syscall::SYSCALL_CALLS.load(Ordering::SeqCst) - calls_before;
    let errors = syscall::SYSCALL_ERRORS.load(Ordering::SeqCst) - errors_before;
    let last = syscall::SYSCALL_LAST_RESULT.load(Ordering::SeqCst);

    unsafe {
        crate::serial::write_line("[SYSCALL] Syscall entry test started.");

        crate::serial::write_string("[SYSCALL] Ping: ");
        crate::write_hex_u64(ping);
        crate::serial::write_line("");

        crate::serial::write_string("[SYSCALL] Add: ");
        crate::write_number(add);
        crate::serial::write_line("");

        crate::serial::write_string("[SYSCALL] Version: ");
        crate::write_hex_u64(version);
        crate::serial::write_line("");

        crate::serial::write_string("[SYSCALL] Errors: ");
        crate::write_number(errors);
        crate::serial::write_line("");
    }

    let ok = ping == PING_VALUE
        && add == 42
        && version == VERSION_VALUE
        && invalid == ERROR_INVALID
        && last == ERROR_INVALID
        && calls == 4
        && errors == 1;

    if !ok {
        unsafe {
            crate::serial::write_line("[SYSCALL] Syscall entry test FAILED.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[SYSCALL] Syscall entry test passed.");
    }

    true
}

/// Initializes the scheduler and runs the boot self-test.
///
/// Returns false when a policy check or the timed tick window fails. The caller
/// stops boot in that case.
pub fn run() -> bool {
    unsafe {
        crate::serial::write_line("[SCHED] Scheduler initialization started.");
    }

    reset_counters();

    if let Err(reason) = setup_tasks() {
        unsafe {
            crate::serial::write_string("[SCHED] Task setup failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[SCHED] Tasks created: 3");
        crate::serial::write_line("[SCHED] Current task: A");
    }

    if !run_policy_test() {
        return false;
    }

    if !run_syscall_test() {
        return false;
    }

    if !run_user_test() {
        return false;
    }

    if !run_loader_tests() {
        return false;
    }

    if !run_switch_test() {
        return false;
    }

    if !run_preempt_test() {
        return false;
    }

    if !run_tick_test() {
        return false;
    }

    if !crate::user_sched::run() {
        return false;
    }

    if !crate::user_sched::run_spawn_test() {
        return false;
    }

    unsafe {
        crate::serial::write_line("[SCHED] Scheduler self-test passed.");
        crate::serial::write_line("[SCHED] Tick stopped; interrupts disabled.");
    }

    true
}
