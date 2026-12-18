#![no_std]

//! Single-core scheduler policy.
//!
//! The scheduler owns a fixed table of kernel tasks and selects the next ready
//! task in round-robin order. It keeps policy only: it does not switch stacks,
//! save registers or run interrupt code. Time advancement, sleep expiry, and
//! selection are separate operations so the kernel can validate and save the
//! live task before it commits a context switch.

pub mod wait;

pub use wait::{
    KeyboardWaitDecision, WaitDescriptor, keyboard_completion_decision, keyboard_wake_matches,
};

/// Task identifier. Identifier zero is reserved for the idle task.
pub type TaskId = u8;

/// Reserved identifier for the idle task.
pub const IDLE_TASK: TaskId = 0;

/// Number of task slots, including the reserved idle identifier.
pub const MAX_TASKS: usize = 24;

/// Stack alignment required by the x86-64 ABI.
pub const STACK_ALIGNMENT: u64 = 16;

/// Bytes reserved at the top of a task stack for the first context frame.
///
/// The frame holds six callee-saved registers, the entry address and eight
/// bytes of padding that keep the entry stack aligned.
pub const CONTEXT_FRAME_BYTES: u64 = 64;

/// Privilege domain of one task.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskKind {
    /// Kernel task that runs at ring 0.
    Kernel,
    /// User task that runs at ring 3 in its own address space.
    User,
}

/// State of one kernel task.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskState {
    /// The slot holds no task.
    Empty,
    /// The task can run.
    Ready,
    /// The task is selected on the processor.
    Running,
    /// The task is waiting for an event and is skipped until woken.
    Blocked,
    /// The task is waiting for a timer deadline and is skipped until it expires.
    Sleeping,
    /// The task has finished and is skipped.
    Finished,
}

/// One kernel task record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Task {
    id: TaskId,
    stack_top: u64,
    kind: TaskKind,
    state: TaskState,
    slices: u64,
    deadline: u64,
}

/// A rejected scheduler operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SchedError {
    /// The identifier is zero, which is reserved for the idle task.
    ReservedId,
    /// The identifier is outside the task table.
    InvalidId,
    /// The identifier already has a task.
    DuplicateId,
    /// The stack top is zero or not 16-byte aligned.
    InvalidStack,
    /// The task does not exist.
    MissingTask,
    /// The task is not ready to start.
    NotReady,
    /// Another task is already running.
    AlreadyRunning,
    /// The task is not in a state that allows this operation.
    InvalidTransition,
}

impl SchedError {
    /// Returns a short diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::ReservedId => "the task identifier is reserved for idle",
            Self::InvalidId => "the task identifier is outside the table",
            Self::DuplicateId => "the task identifier already exists",
            Self::InvalidStack => "the task stack top is invalid",
            Self::MissingTask => "the task does not exist",
            Self::NotReady => "the task is not ready to start",
            Self::AlreadyRunning => "another task is already running",
            Self::InvalidTransition => "the task state does not allow this operation",
        }
    }
}

const EMPTY_TASK: Task = Task {
    id: IDLE_TASK,
    stack_top: 0,
    kind: TaskKind::Kernel,
    state: TaskState::Empty,
    slices: 0,
    deadline: 0,
};

/// Fixed-size round-robin scheduler.
pub struct Scheduler {
    tasks: [Task; MAX_TASKS],
    current: Option<TaskId>,
    last_served: TaskId,
    ticks: u64,
}

impl Scheduler {
    /// Creates an empty scheduler.
    pub const fn new() -> Self {
        Self {
            tasks: [EMPTY_TASK; MAX_TASKS],
            current: None,
            last_served: IDLE_TASK,
            ticks: 0,
        }
    }

    /// Adds one ready task with a reserved stack.
    ///
    /// The stack top must be non-zero and 16-byte aligned. The slot is indexed
    /// by the identifier, so the identifier must be in `1..MAX_TASKS`.
    pub fn add(&mut self, id: TaskId, stack_top: u64) -> Result<(), SchedError> {
        self.add_with_kind(id, stack_top, TaskKind::Kernel)
    }

    /// Adds one ready user task with a reserved user stack.
    ///
    /// User tasks follow the same identifier and stack rules as kernel tasks.
    /// The kernel decides when the task needs its own address space.
    pub fn add_user(&mut self, id: TaskId, stack_top: u64) -> Result<(), SchedError> {
        self.add_with_kind(id, stack_top, TaskKind::User)
    }

    fn add_with_kind(
        &mut self,
        id: TaskId,
        stack_top: u64,
        kind: TaskKind,
    ) -> Result<(), SchedError> {
        if id == IDLE_TASK {
            return Err(SchedError::ReservedId);
        }

        if usize::from(id) >= MAX_TASKS {
            return Err(SchedError::InvalidId);
        }

        if stack_top <= CONTEXT_FRAME_BYTES || !stack_top.is_multiple_of(STACK_ALIGNMENT) {
            return Err(SchedError::InvalidStack);
        }

        let slot = &mut self.tasks[usize::from(id)];

        if slot.state != TaskState::Empty {
            return Err(SchedError::DuplicateId);
        }

        *slot = Task {
            id,
            stack_top,
            kind,
            state: TaskState::Ready,
            slices: 0,
            deadline: 0,
        };

        Ok(())
    }

    /// Selects the first task and marks it running.
    pub fn start(&mut self, id: TaskId) -> Result<(), SchedError> {
        if self.current.is_some() {
            return Err(SchedError::AlreadyRunning);
        }

        let slot = self.task_mut(id)?;

        if slot.state != TaskState::Ready {
            return Err(SchedError::NotReady);
        }

        slot.state = TaskState::Running;
        self.current = Some(id);
        self.last_served = id;

        Ok(())
    }

    /// Advances the monotonic tick counter by one and returns the new time.
    ///
    /// This does not expire sleepers or select a task. Callers separate time
    /// advancement from selection so a failed preemption validation cannot
    /// leave the scheduler and CPU with different running tasks.
    pub fn advance_time(&mut self) -> u64 {
        self.ticks = self.ticks.saturating_add(1);
        self.ticks
    }

    /// Moves every sleeping task whose deadline has passed back to ready.
    ///
    /// The deadline comparison is inclusive (`deadline <= now`). Deadlines
    /// cleared on wake are zero and are not re-armed. Returns the number of
    /// tasks that became ready.
    pub fn expire_sleepers(&mut self, now: u64) -> usize {
        let mut expired = 0;

        for slot in &mut self.tasks {
            if slot.state == TaskState::Sleeping && slot.deadline <= now {
                slot.state = TaskState::Ready;
                slot.deadline = 0;
                expired += 1;
            }
        }

        expired
    }

    /// Selects one ready task to run, or `None` when no task is ready.
    ///
    /// Selection scans from `(last_served + 1) % MAX_TASKS` and skips empty,
    /// finished, blocked and sleeping slots. If a task is already running,
    /// this returns that task without changing state so a second running task
    /// can never be created by accident.
    pub fn select_ready(&mut self) -> Option<TaskId> {
        if let Some(current) = self.current {
            if self
                .tasks
                .get(usize::from(current))
                .is_some_and(|slot| slot.state == TaskState::Running)
            {
                return Some(current);
            }

            self.current = None;
        }

        let start = usize::from(self.last_served).saturating_add(1) % MAX_TASKS;

        for offset in 0..MAX_TASKS {
            let index = (start + offset) % MAX_TASKS;
            let slot = &mut self.tasks[index];

            if slot.state == TaskState::Ready {
                slot.state = TaskState::Running;
                slot.slices = slot.slices.saturating_add(1);
                self.current = Some(slot.id);
                self.last_served = slot.id;

                return Some(slot.id);
            }
        }

        self.current = None;
        None
    }

    /// Rotates the running task back to ready and selects the next task.
    ///
    /// The fairness cursor (`last_served`) is independent of `current`, so
    /// blocking, finishing, waking, or sleeping a low-numbered task cannot
    /// reset selection back to the start of the table.
    pub fn rotate(&mut self) -> Option<TaskId> {
        if let Some(id) = self.current.take()
            && let Some(slot) = self.tasks.get_mut(usize::from(id))
            && slot.state == TaskState::Running
        {
            slot.state = TaskState::Ready;
        }

        self.select_ready()
    }

    /// Legacy tick operation: advances time, expires sleepers, and rotates.
    ///
    /// The user scheduler must call the separate operations so it can validate
    /// the live frame before committing a selection. Legacy kernel tests use
    /// this combined operation.
    pub fn tick(&mut self) -> Option<TaskId> {
        let now = self.advance_time();
        let _ = self.expire_sleepers(now);
        self.rotate()
    }

    /// Marks one existing task finished.
    ///
    /// This is also the teardown path for a ready, blocked, or sleeping task
    /// that will never run again. Finishing the current task clears the
    /// current slot. Finishing an already-finished task is an idempotent
    /// success so cleanup retries do not fail.
    pub fn finish(&mut self, id: TaskId) -> Result<(), SchedError> {
        let slot = self.task_mut(id)?;

        if slot.state != TaskState::Finished {
            slot.state = TaskState::Finished;
        }

        slot.deadline = 0;

        if self.current == Some(id) {
            self.current = None;
        }

        Ok(())
    }

    /// Blocks the running task until [`Scheduler::wake`] is called.
    pub fn block(&mut self, id: TaskId) -> Result<(), SchedError> {
        let slot = self.task_mut(id)?;

        if slot.state != TaskState::Running {
            return Err(SchedError::InvalidTransition);
        }

        slot.state = TaskState::Blocked;
        slot.deadline = 0;
        self.current = None;

        Ok(())
    }

    /// Puts the running task to sleep until the inclusive deadline.
    ///
    /// The task is woken by [`Scheduler::expire_sleepers`] when `now >=
    /// deadline`. The caller computes the deadline with saturating addition.
    pub fn sleep(&mut self, id: TaskId, deadline: u64) -> Result<(), SchedError> {
        let slot = self.task_mut(id)?;

        if slot.state != TaskState::Running {
            return Err(SchedError::InvalidTransition);
        }

        slot.state = TaskState::Sleeping;
        slot.deadline = deadline;
        self.current = None;

        Ok(())
    }

    /// Wakes one blocked task and makes it ready.
    pub fn wake(&mut self, id: TaskId) -> Result<(), SchedError> {
        let slot = self.task_mut(id)?;

        if slot.state != TaskState::Blocked {
            return Err(SchedError::InvalidTransition);
        }

        slot.state = TaskState::Ready;
        slot.deadline = 0;

        Ok(())
    }

    /// Wakes one blocked or sleeping task immediately and makes it ready.
    ///
    /// IPC completions, cancellation and peer death must wake a task even
    /// when it is waiting with a timeout. The wait state is cleared and the
    /// old deadline is discarded so a later expiry cannot change the slot.
    pub fn wake_waiting(&mut self, id: TaskId) -> Result<(), SchedError> {
        let slot = self.task_mut(id)?;

        if !matches!(slot.state, TaskState::Blocked | TaskState::Sleeping) {
            return Err(SchedError::InvalidTransition);
        }

        slot.state = TaskState::Ready;
        slot.deadline = 0;

        Ok(())
    }

    /// Releases a finished task slot so its identifier can be reused.
    pub fn remove_finished(&mut self, id: TaskId) -> Result<(), SchedError> {
        let slot = self.task_mut(id)?;

        if slot.state != TaskState::Finished {
            return Err(SchedError::InvalidTransition);
        }

        *slot = EMPTY_TASK;

        Ok(())
    }

    /// Returns the selected task identifier.
    pub fn current(&self) -> Option<TaskId> {
        self.current
    }

    /// Returns the last task identifier selected or started.
    pub fn last_served(&self) -> TaskId {
        self.last_served
    }

    /// Returns the sleep deadline of one task, or `None` when it has no slot.
    pub fn deadline(&self, id: TaskId) -> Option<u64> {
        self.task(id).map(|task| task.deadline)
    }

    /// Returns true when at least one task is blocked or sleeping.
    pub fn has_waiting_tasks(&self) -> bool {
        self.tasks
            .iter()
            .any(|task| matches!(task.state, TaskState::Blocked | TaskState::Sleeping))
    }

    /// Returns the current monotonic tick time.
    pub fn now(&self) -> u64 {
        self.ticks
    }

    /// Returns the privilege domain of one task.
    pub fn kind(&self, id: TaskId) -> Option<TaskKind> {
        self.task(id).map(|task| task.kind)
    }

    /// Returns one task record.
    pub fn task(&self, id: TaskId) -> Option<&Task> {
        self.tasks
            .get(usize::from(id))
            .filter(|task| task.state != TaskState::Empty)
    }

    /// Returns the number of ready or running tasks.
    pub fn ready_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|task| matches!(task.state, TaskState::Ready | TaskState::Running))
            .count()
    }

    /// Returns the number of task slots in use.
    pub fn task_count(&self) -> usize {
        self.tasks
            .iter()
            .filter(|task| task.state != TaskState::Empty)
            .count()
    }

    /// Returns how many ticks the scheduler processed.
    pub fn ticks(&self) -> u64 {
        self.ticks
    }

    /// Returns how many times one task was selected.
    pub fn slices(&self, id: TaskId) -> u64 {
        self.tasks
            .get(usize::from(id))
            .map_or(0, |task| task.slices)
    }

    fn task_mut(&mut self, id: TaskId) -> Result<&mut Task, SchedError> {
        if id == IDLE_TASK || usize::from(id) >= MAX_TASKS {
            return Err(SchedError::InvalidId);
        }

        let slot = &mut self.tasks[usize::from(id)];

        if slot.state == TaskState::Empty {
            return Err(SchedError::MissingTask);
        }

        Ok(slot)
    }
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new()
    }
}

/// Returns the first saved stack pointer for one task stack.
///
/// The pointer is 16-byte aligned and leaves [`CONTEXT_FRAME_BYTES`] for the
/// initial register frame and the entry address.
pub fn initial_stack_pointer(stack_top: u64) -> Result<u64, SchedError> {
    if stack_top <= CONTEXT_FRAME_BYTES || !stack_top.is_multiple_of(STACK_ALIGNMENT) {
        return Err(SchedError::InvalidStack);
    }

    Ok(stack_top - CONTEXT_FRAME_BYTES)
}

/// Returns the kind of one task, or `None` when the slot is unused.
pub fn task_kind(scheduler: &Scheduler, id: TaskId) -> Option<TaskKind> {
    scheduler.kind(id)
}

/// Returns the state of one task, or `Empty` when the slot is unused.
pub fn task_state(scheduler: &Scheduler, id: TaskId) -> TaskState {
    scheduler
        .tasks
        .get(usize::from(id))
        .map_or(TaskState::Empty, |task| task.state)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STACK_A: u64 = 0xffff_9000_0000_4000;
    const STACK_B: u64 = 0xffff_9000_0000_8000;
    const STACK_C: u64 = 0xffff_9000_0000_c000;

    fn three_tasks() -> Scheduler {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.add(1, STACK_A), Ok(()));
        assert_eq!(scheduler.add(2, STACK_B), Ok(()));
        assert_eq!(scheduler.add(3, STACK_C), Ok(()));

        scheduler
    }

    #[test]
    fn a_new_scheduler_is_empty() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.task_count(), 0);
        assert_eq!(scheduler.ready_count(), 0);
        assert_eq!(scheduler.current(), None);
        assert_eq!(scheduler.ticks(), 0);
        assert_eq!(scheduler.tick(), None);
    }

    #[test]
    fn adds_ready_tasks() {
        let scheduler = three_tasks();

        assert_eq!(scheduler.task_count(), 3);
        assert_eq!(scheduler.ready_count(), 3);
        assert_eq!(
            scheduler.task(1).map(|task| task.state),
            Some(TaskState::Ready)
        );
        assert_eq!(task_state(&scheduler, 2), TaskState::Ready);
    }

    #[test]
    fn rejects_the_reserved_id() {
        let mut scheduler = Scheduler::new();

        assert_eq!(
            scheduler.add(IDLE_TASK, STACK_A),
            Err(SchedError::ReservedId)
        );
    }

    #[test]
    fn rejects_an_id_outside_the_table() {
        let mut scheduler = Scheduler::new();

        assert_eq!(
            scheduler.add(MAX_TASKS as TaskId, STACK_A),
            Err(SchedError::InvalidId)
        );
    }

    #[test]
    fn rejects_a_duplicate_id() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.add(1, STACK_A), Ok(()));
        assert_eq!(scheduler.add(1, STACK_B), Err(SchedError::DuplicateId));
        assert_eq!(scheduler.task_count(), 1);
    }

    #[test]
    fn rejects_an_invalid_stack_top() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.add(1, 0), Err(SchedError::InvalidStack));
        assert_eq!(scheduler.add(1, STACK_A + 8), Err(SchedError::InvalidStack));
    }

    #[test]
    fn starts_a_ready_task() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.current(), Some(1));
        assert_eq!(task_state(&scheduler, 1), TaskState::Running);
        assert_eq!(scheduler.ready_count(), 3);
    }

    #[test]
    fn rejects_starting_twice() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.start(2), Err(SchedError::AlreadyRunning));
    }

    #[test]
    fn rejects_starting_a_missing_task() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(4), Err(SchedError::MissingTask));
    }

    #[test]
    fn selects_tasks_in_round_robin_order() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));

        let order: [Option<TaskId>; 5] = [
            scheduler.tick(),
            scheduler.tick(),
            scheduler.tick(),
            scheduler.tick(),
            scheduler.tick(),
        ];

        assert_eq!(order, [Some(2), Some(3), Some(1), Some(2), Some(3)]);
        assert_eq!(scheduler.slices(1), 1);
        assert_eq!(scheduler.slices(2), 2);
        assert_eq!(scheduler.slices(3), 2);
        assert_eq!(scheduler.ticks(), 5);
    }

    #[test]
    fn skips_a_finished_task() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.finish(1), Ok(()));
        assert_eq!(scheduler.current(), None);
        assert_eq!(scheduler.tick(), Some(2));
        assert_eq!(scheduler.tick(), Some(3));
        assert_eq!(scheduler.tick(), Some(2));
    }

    #[test]
    fn a_single_task_keeps_the_processor() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.add(1, STACK_A), Ok(()));
        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.tick(), Some(1));
        assert_eq!(scheduler.tick(), Some(1));
        assert_eq!(scheduler.slices(1), 2);
    }

    #[test]
    fn returns_none_when_no_task_is_ready() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.add(1, STACK_A), Ok(()));
        assert_eq!(scheduler.finish(1), Ok(()));
        assert_eq!(scheduler.tick(), None);
        assert_eq!(scheduler.current(), None);
    }

    #[test]
    fn rejects_finishing_a_missing_task() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.finish(1), Err(SchedError::MissingTask));
    }

    #[test]
    fn adds_a_user_task() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.add_user(3, STACK_C), Ok(()));
        assert_eq!(scheduler.kind(3), Some(TaskKind::User));
        assert_eq!(scheduler.kind(1), None);
        assert_eq!(task_kind(&scheduler, 3), Some(TaskKind::User));
    }

    #[test]
    fn a_kernel_task_has_the_kernel_kind() {
        let scheduler = three_tasks();

        assert_eq!(scheduler.kind(1), Some(TaskKind::Kernel));
    }

    #[test]
    fn blocks_and_wakes_a_task() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.block(1), Ok(()));
        assert_eq!(task_state(&scheduler, 1), TaskState::Blocked);
        assert_eq!(scheduler.current(), None);
        assert_eq!(scheduler.tick(), Some(2));
        assert_eq!(scheduler.wake(1), Ok(()));
        assert_eq!(task_state(&scheduler, 1), TaskState::Ready);
        assert_eq!(scheduler.tick(), Some(3));
        assert_eq!(scheduler.tick(), Some(1));
    }

    #[test]
    fn rejects_invalid_block_wake_and_remove() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.block(1), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.wake(1), Err(SchedError::InvalidTransition));
        assert_eq!(
            scheduler.remove_finished(1),
            Err(SchedError::InvalidTransition)
        );
        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.finish(1), Ok(()));
        assert_eq!(scheduler.remove_finished(1), Ok(()));
        assert_eq!(task_state(&scheduler, 1), TaskState::Empty);
    }

    #[test]
    fn wake_waiting_wakes_blocked_and_sleeping_tasks() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.block(1), Ok(()));
        assert_eq!(scheduler.wake_waiting(1), Ok(()));
        assert_eq!(task_state(&scheduler, 1), TaskState::Ready);

        let mut scheduler = three_tasks();
        assert_eq!(scheduler.start(2), Ok(()));
        assert_eq!(scheduler.sleep(2, 99), Ok(()));
        assert_eq!(scheduler.deadline(2), Some(99));
        assert_eq!(scheduler.wake_waiting(2), Ok(()));
        assert_eq!(task_state(&scheduler, 2), TaskState::Ready);
        assert_eq!(scheduler.deadline(2), Some(0));
        assert_eq!(
            scheduler.wake_waiting(2),
            Err(SchedError::InvalidTransition)
        );
        assert_eq!(
            scheduler.wake_waiting(3),
            Err(SchedError::InvalidTransition)
        );
    }

    #[test]
    fn user_tasks_follow_the_same_add_rules() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.add_user(0, STACK_A), Err(SchedError::ReservedId));
        assert_eq!(
            scheduler.add_user(1, STACK_A + 8),
            Err(SchedError::InvalidStack)
        );
        assert_eq!(scheduler.add(1, STACK_A), Ok(()));
        assert_eq!(scheduler.add_user(1, STACK_B), Err(SchedError::DuplicateId));
    }

    #[test]
    fn reports_clear_error_descriptions() {
        assert_eq!(
            SchedError::ReservedId.description(),
            "the task identifier is reserved for idle"
        );
        assert_eq!(
            SchedError::InvalidStack.description(),
            "the task stack top is invalid"
        );
        assert_eq!(
            SchedError::AlreadyRunning.description(),
            "another task is already running"
        );
    }

    #[test]
    fn the_default_scheduler_is_empty() {
        let scheduler = Scheduler::default();

        assert_eq!(scheduler.task_count(), 0);
    }

    #[test]
    fn computes_an_aligned_initial_stack_pointer() {
        let pointer = initial_stack_pointer(0x1_0000).unwrap();

        assert_eq!(pointer, 0x1_0000 - CONTEXT_FRAME_BYTES);
        assert!(pointer.is_multiple_of(STACK_ALIGNMENT));
        assert_eq!(pointer + CONTEXT_FRAME_BYTES, 0x1_0000);
    }

    #[test]
    fn rejects_a_stack_too_small_for_the_frame() {
        assert_eq!(
            initial_stack_pointer(CONTEXT_FRAME_BYTES - STACK_ALIGNMENT),
            Err(SchedError::InvalidStack)
        );
    }

    #[test]
    fn rejects_a_misaligned_frame_stack() {
        assert_eq!(
            initial_stack_pointer(0x1_0008),
            Err(SchedError::InvalidStack)
        );
    }

    #[derive(Debug, PartialEq, Eq)]
    struct Snapshot {
        states: [TaskState; MAX_TASKS],
        deadlines: [u64; MAX_TASKS],
        slices: [u64; MAX_TASKS],
        current: Option<TaskId>,
        last_served: TaskId,
        task_count: usize,
        ready_count: usize,
        ticks: u64,
    }

    fn snapshot(scheduler: &Scheduler) -> Snapshot {
        let mut states = [TaskState::Empty; MAX_TASKS];
        let mut deadlines = [0u64; MAX_TASKS];
        let mut slices = [0u64; MAX_TASKS];

        for (id, state) in states.iter_mut().enumerate() {
            let id = id as TaskId;
            *state = task_state(scheduler, id);
            deadlines[id as usize] = scheduler.deadline(id).unwrap_or(0);
            slices[id as usize] = scheduler.slices(id);
        }

        Snapshot {
            states,
            deadlines,
            slices,
            current: scheduler.current(),
            last_served: scheduler.last_served(),
            task_count: scheduler.task_count(),
            ready_count: scheduler.ready_count(),
            ticks: scheduler.ticks(),
        }
    }

    fn assert_consistent(scheduler: &Scheduler) {
        let mut task_count = 0;
        let mut ready_count = 0;
        let mut running_count = 0;
        let mut waiting_count = 0;

        for id in 0..MAX_TASKS {
            let id = id as TaskId;
            match task_state(scheduler, id) {
                TaskState::Empty => {}
                TaskState::Ready => {
                    task_count += 1;
                    ready_count += 1;
                    assert_eq!(scheduler.deadline(id), Some(0));
                }
                TaskState::Running => {
                    task_count += 1;
                    ready_count += 1;
                    running_count += 1;
                    assert_eq!(scheduler.deadline(id), Some(0));
                }
                TaskState::Blocked => {
                    task_count += 1;
                    waiting_count += 1;
                    assert_eq!(scheduler.deadline(id), Some(0));
                }
                TaskState::Sleeping => {
                    task_count += 1;
                    waiting_count += 1;
                }
                TaskState::Finished => {
                    task_count += 1;
                    assert_eq!(scheduler.deadline(id), Some(0));
                }
            }
        }

        assert_eq!(scheduler.task_count(), task_count);
        assert_eq!(scheduler.ready_count(), ready_count);
        assert_eq!(scheduler.has_waiting_tasks(), waiting_count > 0);

        match scheduler.current() {
            Some(current) => {
                assert_eq!(running_count, 1);
                assert_eq!(task_state(scheduler, current), TaskState::Running);
            }
            None => assert_eq!(running_count, 0),
        }
    }

    #[test]
    fn three_hundred_ticks_keep_round_robin_order_and_accounting() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_consistent(&scheduler);

        for tick in 0u64..300 {
            let expected = (((tick + 1) % 3) + 1) as TaskId;

            assert_eq!(scheduler.tick(), Some(expected));
            assert_consistent(&scheduler);
        }

        assert_eq!(scheduler.ticks(), 300);
        assert_eq!(scheduler.task_count(), 3);
        assert_eq!(scheduler.ready_count(), 3);
        assert_eq!(scheduler.current(), Some(1));
        assert_eq!(scheduler.slices(1), 100);
        assert_eq!(scheduler.slices(2), 100);
        assert_eq!(scheduler.slices(3), 100);
    }

    #[test]
    fn block_tick_wake_and_remove_leave_no_slot_leak() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.block(1), Ok(()));
        assert_consistent(&scheduler);

        assert_eq!(scheduler.tick(), Some(2));
        assert_eq!(scheduler.tick(), Some(3));
        assert_eq!(scheduler.tick(), Some(2));
        assert_eq!(scheduler.wake(1), Ok(()));
        assert_eq!(scheduler.tick(), Some(3));
        assert_eq!(scheduler.tick(), Some(1));
        assert_consistent(&scheduler);

        for id in 1..=3 {
            assert_eq!(scheduler.finish(id), Ok(()));
        }

        assert_eq!(scheduler.current(), None);
        assert_eq!(scheduler.ready_count(), 0);
        assert_eq!(scheduler.task_count(), 3);

        for id in 1..=3 {
            assert_eq!(scheduler.remove_finished(id), Ok(()));
        }

        assert_eq!(scheduler.task_count(), 0);
        assert_eq!(scheduler.ready_count(), 0);
        assert_eq!(scheduler.current(), None);
        assert_consistent(&scheduler);
    }

    #[test]
    fn failed_transitions_leave_scheduler_state_unchanged() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        let before = snapshot(&scheduler);

        assert_eq!(scheduler.add(1, STACK_B), Err(SchedError::DuplicateId));
        assert_eq!(scheduler.add(0, STACK_A), Err(SchedError::ReservedId));
        assert_eq!(
            scheduler.add(MAX_TASKS as TaskId, STACK_A),
            Err(SchedError::InvalidId)
        );
        assert_eq!(scheduler.add(4, 0), Err(SchedError::InvalidStack));
        assert_eq!(scheduler.start(2), Err(SchedError::AlreadyRunning));
        assert_eq!(scheduler.start(4), Err(SchedError::AlreadyRunning));
        assert_eq!(scheduler.block(2), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.wake(1), Err(SchedError::InvalidTransition));
        assert_eq!(
            scheduler.remove_finished(1),
            Err(SchedError::InvalidTransition)
        );
        assert_eq!(scheduler.finish(4), Err(SchedError::MissingTask));
        assert_eq!(scheduler.finish(0), Err(SchedError::InvalidId));
        assert_eq!(scheduler.block(0), Err(SchedError::InvalidId));
        assert_eq!(scheduler.wake(0), Err(SchedError::InvalidId));
        assert_eq!(scheduler.remove_finished(0), Err(SchedError::InvalidId));

        assert_eq!(snapshot(&scheduler), before);
        assert_consistent(&scheduler);
    }

    #[test]
    fn invalid_ids_and_stacks_do_not_mutate_an_empty_scheduler() {
        let mut scheduler = Scheduler::new();
        let before = snapshot(&scheduler);

        assert_eq!(scheduler.add(0, STACK_A), Err(SchedError::ReservedId));
        assert_eq!(
            scheduler.add(MAX_TASKS as TaskId, STACK_A),
            Err(SchedError::InvalidId)
        );
        assert_eq!(scheduler.add(1, 0), Err(SchedError::InvalidStack));
        assert_eq!(scheduler.add(1, STACK_A + 8), Err(SchedError::InvalidStack));
        assert_eq!(
            scheduler.add(1, CONTEXT_FRAME_BYTES),
            Err(SchedError::InvalidStack)
        );
        assert_eq!(
            scheduler.add(1, CONTEXT_FRAME_BYTES - STACK_ALIGNMENT),
            Err(SchedError::InvalidStack)
        );

        assert_eq!(snapshot(&scheduler), before);

        assert_eq!(scheduler.start(0), Err(SchedError::InvalidId));
        assert_eq!(
            scheduler.start(MAX_TASKS as TaskId),
            Err(SchedError::InvalidId)
        );
        assert_eq!(scheduler.block(0), Err(SchedError::InvalidId));
        assert_eq!(scheduler.wake(0), Err(SchedError::InvalidId));
        assert_eq!(scheduler.finish(0), Err(SchedError::InvalidId));
        assert_eq!(scheduler.remove_finished(0), Err(SchedError::InvalidId));

        assert_eq!(snapshot(&scheduler), before);
        assert_consistent(&scheduler);
    }

    #[test]
    fn every_slot_can_be_finished_removed_and_reused() {
        let mut scheduler = Scheduler::new();

        for id in 1..MAX_TASKS {
            let id = id as TaskId;
            let stack = STACK_A + u64::from(id) * 0x1000;

            assert_eq!(scheduler.add(id, stack), Ok(()));
            assert_eq!(scheduler.start(id), Ok(()));
            assert_eq!(scheduler.finish(id), Ok(()));
            assert_eq!(scheduler.current(), None);
            assert_eq!(scheduler.remove_finished(id), Ok(()));
            assert_eq!(scheduler.task_count(), 0);
            assert_eq!(scheduler.ready_count(), 0);
            assert_consistent(&scheduler);

            assert_eq!(scheduler.add_user(id, stack), Ok(()));
            assert_eq!(scheduler.kind(id), Some(TaskKind::User));
            assert_eq!(scheduler.slices(id), 0);
            assert_eq!(scheduler.finish(id), Ok(()));
            assert_eq!(scheduler.remove_finished(id), Ok(()));

            assert_eq!(scheduler.add(id, stack), Ok(()));
            assert_eq!(scheduler.kind(id), Some(TaskKind::Kernel));
            assert_eq!(scheduler.finish(id), Ok(()));
            assert_eq!(scheduler.remove_finished(id), Ok(()));
            assert_eq!(scheduler.task_count(), 0);
            assert_consistent(&scheduler);
        }
    }

    #[test]
    fn finish_releases_ready_and_blocked_tasks_for_teardown() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.block(1), Ok(()));
        assert_eq!(scheduler.finish(1), Ok(()));
        assert_eq!(task_state(&scheduler, 1), TaskState::Finished);
        assert_eq!(scheduler.current(), None);

        assert_eq!(scheduler.finish(2), Ok(()));
        assert_eq!(scheduler.finish(3), Ok(()));
        assert_eq!(scheduler.ready_count(), 0);
        assert_eq!(scheduler.task_count(), 3);
        assert_consistent(&scheduler);

        for id in 1..=3 {
            assert_eq!(scheduler.remove_finished(id), Ok(()));
        }

        assert_eq!(scheduler.task_count(), 0);
        assert_consistent(&scheduler);
    }

    #[test]
    fn tick_without_ready_tasks_clears_current_and_wake_restores_it() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.add(1, STACK_A), Ok(()));
        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.block(1), Ok(()));

        assert_eq!(scheduler.tick(), None);
        assert_eq!(scheduler.current(), None);
        assert_eq!(scheduler.ticks(), 1);
        assert_eq!(scheduler.task_count(), 1);
        assert_eq!(scheduler.ready_count(), 0);
        assert_consistent(&scheduler);

        assert_eq!(scheduler.wake(1), Ok(()));
        assert_eq!(scheduler.tick(), Some(1));
        assert_eq!(scheduler.current(), Some(1));
        assert_eq!(scheduler.slices(1), 1);
        assert_consistent(&scheduler);
    }

    #[test]
    fn rejects_a_stack_top_that_leaves_no_room_for_the_context_frame() {
        assert_eq!(
            initial_stack_pointer(CONTEXT_FRAME_BYTES),
            Err(SchedError::InvalidStack)
        );
        assert_eq!(
            initial_stack_pointer(CONTEXT_FRAME_BYTES + STACK_ALIGNMENT),
            Ok(STACK_ALIGNMENT)
        );

        let mut scheduler = Scheduler::new();

        assert_eq!(
            scheduler.add(1, CONTEXT_FRAME_BYTES),
            Err(SchedError::InvalidStack)
        );
        assert_eq!(
            scheduler.add(1, CONTEXT_FRAME_BYTES + STACK_ALIGNMENT),
            Ok(())
        );
    }

    #[test]
    fn finish_is_idempotent_and_remove_finished_is_strict() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.finish(1), Ok(()));
        assert_eq!(scheduler.current(), None);
        assert_eq!(scheduler.finish(1), Ok(()));
        assert_eq!(task_state(&scheduler, 1), TaskState::Finished);
        assert_eq!(scheduler.slices(1), 0);
        assert_eq!(scheduler.remove_finished(1), Ok(()));
        assert_eq!(scheduler.remove_finished(1), Err(SchedError::MissingTask));
        assert_eq!(
            scheduler.remove_finished(2),
            Err(SchedError::InvalidTransition)
        );
        assert_eq!(scheduler.finish(1), Err(SchedError::MissingTask));
        assert_consistent(&scheduler);
    }

    #[test]
    fn sleeping_waits_for_the_inclusive_deadline() {
        let mut scheduler = Scheduler::new();

        assert_eq!(scheduler.add(1, STACK_A), Ok(()));
        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.sleep(1, 10), Ok(()));
        assert_eq!(task_state(&scheduler, 1), TaskState::Sleeping);
        assert_eq!(scheduler.deadline(1), Some(10));
        assert_eq!(scheduler.current(), None);
        assert_eq!(scheduler.last_served(), 1);
        assert!(scheduler.has_waiting_tasks());

        for expected in 1..=9 {
            assert_eq!(scheduler.advance_time(), expected);
        }

        assert_eq!(scheduler.expire_sleepers(9), 0);
        assert_eq!(task_state(&scheduler, 1), TaskState::Sleeping);
        assert_eq!(scheduler.expire_sleepers(10), 1);
        assert_eq!(task_state(&scheduler, 1), TaskState::Ready);
        assert_eq!(scheduler.deadline(1), Some(0));
        assert_eq!(scheduler.expire_sleepers(10), 0);
        assert_eq!(scheduler.select_ready(), Some(1));
        assert_consistent(&scheduler);
    }

    #[test]
    fn multiple_sleepers_expire_independently_with_saturation() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.sleep(1, 5), Ok(()));
        assert_eq!(scheduler.start(2), Ok(()));
        assert_eq!(scheduler.sleep(2, 7), Ok(()));
        assert_eq!(scheduler.start(3), Ok(()));
        assert_eq!(scheduler.sleep(3, 5), Ok(()));

        assert_eq!(scheduler.expire_sleepers(4), 0);
        assert_eq!(scheduler.expire_sleepers(5), 2);
        assert_eq!(task_state(&scheduler, 1), TaskState::Ready);
        assert_eq!(task_state(&scheduler, 2), TaskState::Sleeping);
        assert_eq!(task_state(&scheduler, 3), TaskState::Ready);
        assert!(scheduler.has_waiting_tasks());
        assert_eq!(scheduler.slices(1), 0);
        assert_eq!(scheduler.slices(3), 0);
        assert_eq!(scheduler.expire_sleepers(6), 0);
        assert_eq!(scheduler.expire_sleepers(7), 1);
        assert_eq!(task_state(&scheduler, 2), TaskState::Ready);
        assert!(!scheduler.has_waiting_tasks());

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.sleep(1, u64::MAX), Ok(()));
        scheduler.ticks = u64::MAX - 1;
        assert_eq!(scheduler.advance_time(), u64::MAX);
        assert_eq!(scheduler.advance_time(), u64::MAX);
        assert_eq!(scheduler.expire_sleepers(u64::MAX), 1);
        assert_eq!(scheduler.deadline(1), Some(0));
        assert_consistent(&scheduler);
    }

    #[test]
    fn time_advance_and_selection_are_separate_operations() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.now(), 0);
        assert_eq!(scheduler.advance_time(), 1);
        assert_eq!(scheduler.now(), 1);
        assert_eq!(scheduler.current(), Some(1));
        assert_eq!(scheduler.slices(1), 0);
        assert_eq!(scheduler.rotate(), Some(2));
        assert_eq!(scheduler.now(), 1);
        assert_eq!(scheduler.slices(2), 1);
        assert_eq!(scheduler.current(), Some(2));
        assert_eq!(scheduler.select_ready(), Some(2));
        assert_eq!(scheduler.slices(2), 1);
        assert_eq!(scheduler.expire_sleepers(1), 0);
        assert_eq!(scheduler.now(), 1);
        assert_consistent(&scheduler);
    }

    #[test]
    fn wake_sleep_and_finish_clear_deadline_and_preserve_cursor() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.last_served(), 1);
        assert_eq!(scheduler.sleep(1, 99), Ok(()));
        assert_eq!(scheduler.last_served(), 1);
        assert_eq!(scheduler.finish(1), Ok(()));
        assert_eq!(scheduler.deadline(1), Some(0));
        assert_eq!(scheduler.last_served(), 1);
        assert_eq!(scheduler.remove_finished(1), Ok(()));
        assert_eq!(scheduler.add(1, STACK_A), Ok(()));
        assert_eq!(scheduler.deadline(1), Some(0));
        assert_eq!(scheduler.last_served(), 1);

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.block(1), Ok(()));
        assert_eq!(scheduler.last_served(), 1);
        assert_eq!(scheduler.wake(1), Ok(()));
        assert_eq!(scheduler.deadline(1), Some(0));
        assert_eq!(scheduler.last_served(), 1);
        assert_consistent(&scheduler);
    }

    #[test]
    fn invalid_transitions_leave_cursor_deadlines_and_slices_unchanged() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.sleep(1, 42), Ok(()));
        let before = snapshot(&scheduler);

        assert_eq!(scheduler.sleep(1, 43), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.block(1), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.wake(1), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.start(0), Err(SchedError::InvalidId));
        assert_eq!(
            scheduler.start(MAX_TASKS as TaskId),
            Err(SchedError::InvalidId)
        );
        assert_eq!(scheduler.start(5), Err(SchedError::MissingTask));
        assert_eq!(scheduler.sleep(0, 1), Err(SchedError::InvalidId));
        assert_eq!(
            scheduler.sleep(MAX_TASKS as TaskId, 1),
            Err(SchedError::InvalidId)
        );
        assert_eq!(scheduler.sleep(5, 1), Err(SchedError::MissingTask));
        assert_eq!(
            scheduler.remove_finished(1),
            Err(SchedError::InvalidTransition)
        );
        assert_eq!(snapshot(&scheduler), before);

        assert_eq!(scheduler.rotate(), Some(2));
        assert_eq!(scheduler.current(), Some(2));
        assert_eq!(scheduler.wake(1), Err(SchedError::InvalidTransition));
        assert_eq!(snapshot(&scheduler).last_served, 2);
        assert_eq!(snapshot(&scheduler).deadlines[1], 42);
        assert_eq!(snapshot(&scheduler).slices[2], 1);
        assert_eq!(scheduler.sleep(2, 55), Ok(()));
        assert_eq!(task_state(&scheduler, 2), TaskState::Sleeping);
        assert_eq!(scheduler.wake(2), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.block(2), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.deadline(2), Some(55));
        assert_consistent(&scheduler);
    }

    #[test]
    fn failed_operations_leave_sleeping_state_unchanged() {
        let mut scheduler = three_tasks();

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.sleep(1, 30), Ok(()));
        let before = snapshot(&scheduler);

        assert_eq!(scheduler.wake(1), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.block(1), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.sleep(1, 31), Err(SchedError::InvalidTransition));
        assert_eq!(scheduler.start(1), Err(SchedError::NotReady));
        assert_eq!(scheduler.add(0, STACK_A), Err(SchedError::ReservedId));
        assert_eq!(
            scheduler.add(MAX_TASKS as TaskId, STACK_A),
            Err(SchedError::InvalidId)
        );
        assert_eq!(scheduler.add(1, STACK_B), Err(SchedError::DuplicateId));
        assert_eq!(
            scheduler.remove_finished(1),
            Err(SchedError::InvalidTransition)
        );
        assert_eq!(snapshot(&scheduler), before);
        assert_consistent(&scheduler);
    }

    #[test]
    fn fairness_cursor_prevents_low_id_starvation() {
        let mut scheduler = Scheduler::new();

        for id in 1..=4 {
            let stack = STACK_A + u64::from(id) * 0x1000;
            assert_eq!(scheduler.add(id, stack), Ok(()));
        }

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.block(1), Ok(()));
        assert_eq!(scheduler.select_ready(), Some(2));
        assert_eq!(scheduler.block(2), Ok(()));
        assert_eq!(scheduler.select_ready(), Some(3));
        assert_eq!(scheduler.block(3), Ok(()));
        assert_eq!(scheduler.select_ready(), Some(4));
        assert_eq!(scheduler.slices(4), 1);

        for _ in 0..10 {
            assert_eq!(scheduler.wake(1), Ok(()));
            assert_eq!(scheduler.wake(2), Ok(()));
            assert_eq!(scheduler.wake(3), Ok(()));
            assert_eq!(scheduler.rotate(), Some(1));
            assert_eq!(scheduler.block(1), Ok(()));
            assert_eq!(scheduler.select_ready(), Some(2));
            assert_eq!(scheduler.block(2), Ok(()));
            assert_eq!(scheduler.select_ready(), Some(3));
            assert_eq!(scheduler.block(3), Ok(()));
            assert_eq!(scheduler.select_ready(), Some(4));
            assert_consistent(&scheduler);
        }

        assert_eq!(scheduler.slices(4), 11);
        assert_eq!(task_state(&scheduler, 4), TaskState::Running);
        assert_eq!(scheduler.current(), Some(4));
        assert_consistent(&scheduler);
    }

    #[test]
    fn fairness_holds_when_low_ids_finish_and_are_reused() {
        let mut scheduler = Scheduler::new();

        for id in 1..=4 {
            let stack = STACK_A + u64::from(id) * 0x1000;
            assert_eq!(scheduler.add(id, stack), Ok(()));
        }

        assert_eq!(scheduler.start(1), Ok(()));
        assert_eq!(scheduler.finish(1), Ok(()));
        assert_eq!(scheduler.remove_finished(1), Ok(()));
        assert_eq!(scheduler.add(1, STACK_A), Ok(()));
        assert_eq!(scheduler.last_served(), 1);
        assert_eq!(scheduler.select_ready(), Some(2));
        assert_eq!(scheduler.last_served(), 2);
        assert_eq!(scheduler.finish(2), Ok(()));
        assert_eq!(scheduler.remove_finished(2), Ok(()));
        assert_eq!(scheduler.add(2, STACK_B), Ok(()));
        assert_eq!(scheduler.last_served(), 2);
        assert_eq!(scheduler.select_ready(), Some(3));
        assert_eq!(scheduler.select_ready(), Some(3));
        assert_eq!(scheduler.slices(4), 0);
        assert_eq!(scheduler.rotate(), Some(4));
        assert_eq!(scheduler.rotate(), Some(1));
        assert_eq!(scheduler.rotate(), Some(2));
        assert_eq!(scheduler.rotate(), Some(3));
        assert_eq!(scheduler.rotate(), Some(4));
        assert_eq!(scheduler.slices(4), 2);
        assert_eq!(task_state(&scheduler, 4), TaskState::Running);
        assert_consistent(&scheduler);
    }
}
