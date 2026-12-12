//! Single-core scheduler tasks and the boot self-test.
//!
//! `nova-sched` owns the round-robin policy. This module owns the kernel task
//! records, the reserved stacks and the boot test. The calibrated timer calls
//! [`on_tick`] from the interrupt handler.
//!
//! The test does not switch stacks or restore registers. Stack switching is the
//! next milestone, so each task reserves a real stack that the switch can use.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering};

use nova_sched::{Scheduler, TaskId, TaskState, task_state};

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

    if !run_tick_test() {
        return false;
    }

    unsafe {
        crate::serial::write_line("[SCHED] Scheduler self-test passed.");
        crate::serial::write_line("[SCHED] Tick stopped; interrupts disabled.");
    }

    true
}
