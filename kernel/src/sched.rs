//! Single-core scheduler tasks and the boot self-test.
//!
//! `nova-sched` owns the round-robin policy. This module owns the kernel task
//! records, the reserved stacks and the boot test. The calibrated timer calls
//! [`on_tick`] from the interrupt handler.
//!
//! K4.6 proved the policy and the calibrated tick. K4.7 added a cooperative
//! context switch: two tasks on reserved stacks alternate through the scheduler
//! and return to the boot context. K4.8 adds interrupt-driven preemption: the
//! timer handler switches between the two running tasks.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use nova_sched::{Scheduler, TaskId, TaskKind, TaskState, task_kind, task_state};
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
static SLICES: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// Returns the scheduler pointer.
fn scheduler() -> *mut Scheduler {
    core::ptr::addr_of_mut!(SCHEDULER)
}

/// Advances the scheduler by one tick. Called from the timer interrupt.
///
/// Returns the selected task so the interrupt path can preempt to it.
pub fn on_tick() -> Option<TaskId> {
    TICK_COUNT.fetch_add(1, Ordering::SeqCst);

    // Safety: the kernel is single-core, timer entry clears IF and the boot
    // code reads the scheduler only with interrupts disabled.
    let selected = unsafe { (*scheduler()).tick() };

    if let Some(id) = selected {
        SLICES[usize::from(id)].fetch_add(1, Ordering::SeqCst);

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

/// The process address space.
static mut PROCESS_SPACE: crate::arch::x86_64::process::AddressSpace =
    crate::arch::x86_64::process::AddressSpace::EMPTY;

/// Resumes the saved boot context after a ring-3 exit.
///
/// Called from the syscall handler. The handler runs on the TSS ring-0 stack;
/// this switch abandons that stack and returns to the boot context saved by
/// [`run_user_test`].
pub fn user_exit(code: u64) -> ! {
    USER_EXIT_CODE.store(code, Ordering::SeqCst);

    let target = USER_RETURN_TARGET.load(Ordering::SeqCst) as usize as *const Context;

    if target.is_null() {
        unsafe {
            crate::serial::write_line("[USER] No kernel return target.");
        }

        crate::halt();
    }

    // The process root shares the kernel mappings, but the boot stack belongs
    // to the kernel root. Restore it before the switch.
    let kernel_cr3 = PROCESS_KERNEL_CR3.load(Ordering::SeqCst);

    if kernel_cr3 != 0 {
        // Safety: the saved value was the active kernel root before entry.
        unsafe {
            crate::arch::x86_64::process::restore(kernel_cr3);
        }
    }

    // Safety: the boot context is live and the syscall stack is abandoned.
    unsafe {
        context::switch(core::ptr::addr_of_mut!(USER_SYSCALL_CONTEXT), target);
    }

    loop {
        core::hint::spin_loop();
    }
}

/// Kernel entry that drops to ring 3.
extern "C" fn user_entry() -> ! {
    // Safety: the user window is mapped and the GDT has ring-3 segments.
    unsafe { crate::arch::x86_64::user::enter_user() }
}

/// Kernel entry that loads the process address space and drops to ring 3.
extern "C" fn process_entry() -> ! {
    let space = unsafe { *core::ptr::addr_of!(PROCESS_SPACE) };

    // Safety: the process root shares the kernel mappings and owns the user
    // pages. Interrupts are disabled in the test.
    let old = unsafe { crate::arch::x86_64::process::enter(space.root) };

    PROCESS_KERNEL_CR3.store(old, Ordering::SeqCst);

    // Safety: the process root maps the same user virtual addresses.
    unsafe { crate::arch::x86_64::user::enter_user() }
}

/// Creates the user task and starts it in a fresh scheduler.
fn setup_process_tasks() -> Result<(), &'static str> {
    // Safety: the boot path has exclusive access while interrupts are off.
    unsafe {
        scheduler().write(Scheduler::new());
    }

    let a = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_A.0).cast::<u8>()) };
    let b = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_B.0).cast::<u8>()) };
    let c = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_C.0).cast::<u8>()) };

    // Safety: the pointer is valid and the boot path has exclusive access.
    let sched = unsafe { &mut *scheduler() };

    sched.add(TASK_A, a).map_err(|error| error.description())?;
    sched.add(TASK_B, b).map_err(|error| error.description())?;
    sched.add(TASK_C, c).map_err(|error| error.description())?;
    sched
        .add_user(
            PROCESS_TASK,
            crate::arch::x86_64::paging::layout::USER_STACK_TOP,
        )
        .map_err(|error| error.description())?;
    sched
        .start(PROCESS_TASK)
        .map_err(|error| error.description())?;

    if task_kind(sched, PROCESS_TASK) != Some(TaskKind::User) {
        return Err("the process task is not a user task");
    }

    if task_state(sched, PROCESS_TASK) != TaskState::Running {
        return Err("the process task did not start");
    }

    Ok(())
}

/// Runs the user task in its own address space.
///
/// The scheduler holds task D as a user task. The kernel switches to D, the
/// entry code loads the process root, and ring-3 code runs on the private
/// pages. `SYS_EXIT` restores the kernel root and returns to boot.
fn run_process_test() -> bool {
    let space = match crate::arch::x86_64::process::create() {
        Ok(space) => space,
        Err(reason) => {
            unsafe {
                crate::serial::write_string("[PROCESS] Address space creation failed: ");
                crate::serial::write_line(reason);
            }

            return false;
        }
    };

    // Safety: this early boot path owns the static slot.
    unsafe {
        core::ptr::addr_of_mut!(PROCESS_SPACE).write(space);
    }

    let hhdm = crate::arch::x86_64::paging::switch::hhdm_offset();

    if let Err(reason) = crate::arch::x86_64::user::copy_program_to(hhdm + space.code_frame) {
        unsafe {
            crate::serial::write_string("[PROCESS] User program copy failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    if let Err(reason) = setup_process_tasks() {
        unsafe {
            crate::serial::write_string("[PROCESS] Task setup failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    USER_EXIT_CODE.store(u64::MAX, Ordering::SeqCst);
    USER_RETURN_TARGET.store(
        core::ptr::addr_of!(PROCESS_RETURN_CONTEXT) as usize as u64,
        Ordering::SeqCst,
    );
    PROCESS_KERNEL_CR3.store(0, Ordering::SeqCst);

    let stack_top = unsafe { stack_top(core::ptr::addr_of_mut!(STACK_C.0).cast::<u8>()) };

    if let Err(reason) = context::prepare(
        core::ptr::addr_of_mut!(PROCESS_ENTRY_CONTEXT),
        stack_top,
        process_entry,
    ) {
        unsafe {
            crate::serial::write_string("[PROCESS] Entry context failed: ");
            crate::serial::write_line(reason);
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[PROCESS] User task D started.");

        // Safety: the process space and entry context are ready.
        context::switch(
            core::ptr::addr_of_mut!(PROCESS_RETURN_CONTEXT),
            core::ptr::addr_of!(PROCESS_ENTRY_CONTEXT),
        );
    }

    let code = USER_EXIT_CODE.load(Ordering::SeqCst);
    let finished = unsafe { (*scheduler()).finish(PROCESS_TASK) };
    let state = unsafe { task_state(&*scheduler(), PROCESS_TASK) };
    let kind = unsafe { task_kind(&*scheduler(), PROCESS_TASK) };
    let kernel_active = crate::arch::x86_64::process::kernel_root_active();

    crate::arch::x86_64::process::report_window();

    unsafe {
        crate::serial::write_string("[PROCESS] Exit code: ");
        crate::write_number(code);
        crate::serial::write_line("");

        crate::serial::write_string("[PROCESS] User task finished: ");
        crate::serial::write_string(if state == TaskState::Finished {
            "D"
        } else {
            "not finished"
        });
        crate::serial::write_line("");

        crate::serial::write_string("[PROCESS] Kernel root active: ");
        crate::serial::write_line(if kernel_active { "yes" } else { "no" });
    }

    let ok = code == 7
        && finished.is_ok()
        && state == TaskState::Finished
        && kind == Some(TaskKind::User)
        && kernel_active
        && crate::arch::x86_64::process::verify(&space);

    if !ok {
        unsafe {
            crate::serial::write_line("[PROCESS] Process test FAILED.");
        }

        return false;
    }

    unsafe {
        crate::serial::write_line("[PROCESS] Process test passed.");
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

    if !run_process_test() {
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

    unsafe {
        crate::serial::write_line("[SCHED] Scheduler self-test passed.");
        crate::serial::write_line("[SCHED] Tick stopped; interrupts disabled.");
    }

    true
}
