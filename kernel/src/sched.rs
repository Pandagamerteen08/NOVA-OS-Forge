//! Single-core scheduler tasks and the boot self-test.
//!
//! `nova-sched` owns the round-robin policy. This module owns the kernel task
//! records, the reserved stacks and the boot test. The calibrated timer calls
//! [`on_tick`] from the interrupt handler.
//!
//! K4.6 proved the policy and the calibrated tick. K4.7 adds a cooperative
//! context switch: two tasks on reserved stacks alternate through the scheduler
//! and return to the boot context.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use nova_sched::{Scheduler, TaskId, TaskState, task_state};

use super::arch::x86_64::context::{self, Context};

/// Stack size reserved for one test task.
const TASK_STACK_SIZE: usize = 16 * 1024;

/// Number of scheduler ticks used by one timed window.
const TEST_TICKS: u64 = 5;

/// Number of scheduler ticks used by the policy test.
const POLICY_TICKS: u64 = 5;

/// Capacity of the selection log.
const ORDER_CAPACITY: usize = 8;

/// Task identifier for the first test task.
const TASK_A: TaskId = 1;

/// Task identifier for the second test task.
const TASK_B: TaskId = 2;

/// Task identifier for the third test task.
const TASK_C: TaskId = 3;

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
pub fn on_tick() {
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
        on_tick();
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

    on_tick();
    on_tick();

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

    if !run_switch_test() {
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
