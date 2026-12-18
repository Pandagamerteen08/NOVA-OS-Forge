//! Process records, identifiers and lifecycle rules for NOVA.
//!
//! The kernel owns address spaces, executable images and user contexts. This
//! crate owns the small, host-testable part: a fixed table of process records,
//! monotonic identifiers, and the legal state transitions. It does not touch
//! page tables, the scheduler or the CPU.

#![no_std]

/// Number of process slots.
pub const MAX_PROCESSES: usize = 16;

/// First process identifier. Zero is never a process.
pub const FIRST_PID: u64 = 1;

/// Crash status used in place of an exit code after a user fault.
pub const FAULT_EXIT_BASE: u64 = 0x8000_0000_0000_0000;

/// Lifecycle state of one process.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessState {
    /// The slot holds no process.
    Empty,
    /// The record exists but the image is not ready.
    Created,
    /// The image is loaded and the process can be scheduled.
    Ready,
    /// The scheduler selected the process.
    ///
    /// A blocked or sleeping scheduler task keeps this process state and ABI
    /// `0x0410` state code 3. The kernel must record an exit or fault before
    /// destroying or detaching the record.
    Running,
    /// The process called exit.
    Exited,
    /// The process faulted and was terminated.
    Faulted,
}

impl ProcessState {
    /// Returns true when the slot holds a live process record.
    pub const fn is_live(self) -> bool {
        !matches!(self, Self::Empty)
    }

    /// Returns true when the process can be destroyed.
    pub const fn can_destroy(self) -> bool {
        matches!(
            self,
            Self::Created | Self::Ready | Self::Exited | Self::Faulted
        )
    }
}

/// One process record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessEntry {
    /// Unique process identifier.
    pub pid: u64,
    /// Lifecycle state.
    pub state: ProcessState,
    /// Scheduler task identifier, once assigned.
    pub task_id: u8,
    /// Exit code or [`FAULT_EXIT_BASE`] plus a fault number.
    pub exit_code: u64,
    /// Fault vector for a faulted process, otherwise zero.
    pub fault_vector: u64,
    /// Parent process identifier, or zero for a boot-created root process.
    pub parent_pid: u64,
}

impl ProcessEntry {
    /// Empty record for fixed-capacity storage.
    pub const EMPTY: Self = Self {
        pid: 0,
        state: ProcessState::Empty,
        task_id: 0,
        exit_code: 0,
        fault_vector: 0,
        parent_pid: 0,
    };
}

/// A created process and its table slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessHandle {
    /// Process identifier.
    pub pid: u64,
    /// Table slot that owns the record.
    pub slot: usize,
}

/// A rejected lifecycle operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessError {
    /// Every process slot is in use.
    TableFull,
    /// The process identifier is not live.
    MissingProcess,
    /// The operation is not valid in the current state.
    InvalidState,
    /// The process has no scheduler task yet.
    MissingTask,
    /// The process identifier space is exhausted.
    IdExhausted,
    /// The parent process is not live or has already finished.
    InvalidParent,
    /// The requested process is not a child of the given parent.
    NotAChild,
    /// The process still has live children that must be reaped first.
    HasChildren,
}

impl ProcessError {
    /// Returns a short diagnostic for serial output or a test.
    pub const fn description(self) -> &'static str {
        match self {
            Self::TableFull => "the process table is full",
            Self::MissingProcess => "the process is not live",
            Self::InvalidState => "the process state does not allow this operation",
            Self::MissingTask => "the process has no scheduler task",
            Self::IdExhausted => "the process identifier space is exhausted",
            Self::InvalidParent => "the parent process is not live",
            Self::NotAChild => "the process is not a child of this parent",
            Self::HasChildren => "the process still has live children",
        }
    }
}

/// Fixed-capacity process table.
pub struct ProcessTable {
    entries: [ProcessEntry; MAX_PROCESSES],
    next_pid: u64,
    live: usize,
}

impl ProcessTable {
    /// Creates an empty table.
    pub const fn new() -> Self {
        Self {
            entries: [ProcessEntry::EMPTY; MAX_PROCESSES],
            next_pid: FIRST_PID,
            live: 0,
        }
    }

    /// Creates one root process record in the `Created` state.
    pub fn create(&mut self) -> Result<ProcessHandle, ProcessError> {
        self.create_child(0)
    }

    /// Creates one process record under a live parent, or a root when
    /// `parent_pid` is zero.
    pub fn create_child(&mut self, parent_pid: u64) -> Result<ProcessHandle, ProcessError> {
        if parent_pid != 0 {
            let parent = self.get(parent_pid).ok_or(ProcessError::InvalidParent)?;

            if matches!(parent.state, ProcessState::Exited | ProcessState::Faulted) {
                return Err(ProcessError::InvalidParent);
            }
        }

        let slot = self
            .entries
            .iter()
            .position(|entry| entry.state == ProcessState::Empty)
            .ok_or(ProcessError::TableFull)?;

        let pid = self.next_pid;

        // The syscall ABI reserves the top five u64 values as error results.
        // Stop one value below that range so a successful SYS_GETPID result
        // can never equal an error value.
        if pid >= u64::MAX - 4 {
            return Err(ProcessError::IdExhausted);
        }

        self.next_pid += 1;

        self.entries[slot] = ProcessEntry {
            pid,
            state: ProcessState::Created,
            task_id: 0,
            exit_code: 0,
            fault_vector: 0,
            parent_pid,
        };
        self.live += 1;

        Ok(ProcessHandle { pid, slot })
    }

    /// Marks a loaded process ready with one scheduler task.
    pub fn mark_ready(&mut self, pid: u64, task_id: u8) -> Result<(), ProcessError> {
        if task_id == 0 {
            return Err(ProcessError::MissingTask);
        }

        let entry = self.entry_mut(pid)?;

        if entry.state != ProcessState::Created {
            return Err(ProcessError::InvalidState);
        }

        entry.task_id = task_id;
        entry.state = ProcessState::Ready;

        Ok(())
    }

    /// Marks a ready process running.
    pub fn start(&mut self, pid: u64) -> Result<(), ProcessError> {
        let entry = self.entry_mut(pid)?;

        if entry.state != ProcessState::Ready {
            return Err(ProcessError::InvalidState);
        }

        entry.state = ProcessState::Running;

        Ok(())
    }

    /// Records a normal exit from a running process.
    pub fn exit(&mut self, pid: u64, code: u64) -> Result<(), ProcessError> {
        let entry = self.entry_mut(pid)?;

        if entry.state != ProcessState::Running {
            return Err(ProcessError::InvalidState);
        }

        entry.state = ProcessState::Exited;
        entry.exit_code = code;

        Ok(())
    }

    /// Records a controlled termination after a user fault.
    pub fn fault(&mut self, pid: u64, vector: u64) -> Result<(), ProcessError> {
        let entry = self.entry_mut(pid)?;

        if entry.state != ProcessState::Running {
            return Err(ProcessError::InvalidState);
        }

        entry.state = ProcessState::Faulted;
        entry.fault_vector = vector;
        entry.exit_code = FAULT_EXIT_BASE | (vector & 0xff);

        Ok(())
    }

    /// Removes one finished or unprepared process record.
    ///
    /// A running process cannot be destroyed. The caller must first stop the
    /// CPU on that process, record the exit or fault, and switch back to the
    /// kernel address space. A parent with live children is also rejected so
    /// a destroy can never detach an orphan child that still owns a table
    /// slot, an address space and a scheduler task. The kernel must reap the
    /// whole descendant subtree before it destroys the parent.
    pub fn destroy(&mut self, pid: u64) -> Result<(), ProcessError> {
        let state = self.get(pid).ok_or(ProcessError::MissingProcess)?.state;

        if !state.can_destroy() {
            return Err(ProcessError::InvalidState);
        }

        if self.has_live_children(pid) {
            return Err(ProcessError::HasChildren);
        }

        let entry = self.entry_mut(pid)?;
        *entry = ProcessEntry::EMPTY;
        self.live -= 1;

        Ok(())
    }

    /// Returns true when a live process still has a live child.
    pub fn has_live_children(&self, pid: u64) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.state.is_live() && entry.parent_pid == pid)
    }

    /// Collects every live descendant of `ancestor_pid` in post-order.
    ///
    /// Every descendant appears before its parent, so a caller can destroy
    /// the returned identifiers from first to last without violating the
    /// live-children rule. The returned count is the number of identifiers
    /// written. A missing ancestor, a root identifier, or a leaf returns
    /// zero. The recursion is bounded by the table capacity, so a corrupted
    /// parent chain cannot make the lookup loop forever.
    pub fn collect_descendants(&self, ancestor_pid: u64, output: &mut [u64]) -> usize {
        if ancestor_pid == 0 || output.is_empty() || self.get(ancestor_pid).is_none() {
            return 0;
        }

        let mut count = 0;
        self.collect_descendants_from(ancestor_pid, 0, output, &mut count);
        count
    }

    fn collect_descendants_from(
        &self,
        parent_pid: u64,
        depth: usize,
        output: &mut [u64],
        count: &mut usize,
    ) {
        if depth > MAX_PROCESSES {
            return;
        }

        for entry in &self.entries {
            if !entry.state.is_live() || entry.parent_pid != parent_pid {
                continue;
            }

            self.collect_descendants_from(entry.pid, depth + 1, output, count);

            if *count < output.len() {
                output[*count] = entry.pid;
                *count += 1;
            }
        }
    }

    /// Returns the parent identifier, or zero for a root process.
    pub fn parent_pid(&self, pid: u64) -> Option<u64> {
        self.get(pid).map(|entry| entry.parent_pid)
    }

    /// Returns a finished child's status to its parent, or `None` when the
    /// child is still live.
    pub fn wait_status(
        &self,
        parent_pid: u64,
        child_pid: u64,
    ) -> Result<Option<u64>, ProcessError> {
        if parent_pid == 0 {
            return Err(ProcessError::InvalidParent);
        }

        let parent = self.get(parent_pid).ok_or(ProcessError::InvalidParent)?;

        if matches!(parent.state, ProcessState::Exited | ProcessState::Faulted) {
            return Err(ProcessError::InvalidParent);
        }

        let child = self.get(child_pid).ok_or(ProcessError::MissingProcess)?;

        if child.parent_pid != parent_pid {
            return Err(ProcessError::NotAChild);
        }

        match child.state {
            ProcessState::Exited | ProcessState::Faulted => Ok(Some(child.exit_code)),
            _ => Ok(None),
        }
    }

    /// Returns one process record.
    pub fn get(&self, pid: u64) -> Option<&ProcessEntry> {
        self.entries
            .iter()
            .find(|entry| entry.state.is_live() && entry.pid == pid)
    }

    /// Returns one process record in a table slot.
    pub fn get_slot(&self, slot: usize) -> Option<&ProcessEntry> {
        self.entries.get(slot).filter(|entry| entry.state.is_live())
    }

    /// Returns the table slot of one process.
    pub fn slot_of(&self, pid: u64) -> Option<usize> {
        self.entries
            .iter()
            .position(|entry| entry.state.is_live() && entry.pid == pid)
    }

    /// Returns the state of one process, or `Empty`.
    pub fn state(&self, pid: u64) -> ProcessState {
        self.get(pid)
            .map_or(ProcessState::Empty, |entry| entry.state)
    }

    /// Returns the scheduler task identifier of one process.
    pub fn task_id(&self, pid: u64) -> Option<u8> {
        self.get(pid)
            .map(|entry| entry.task_id)
            .filter(|task| *task != 0)
    }

    /// Detaches a finished or not-yet-started process from its scheduler task.
    ///
    /// The kernel releases the scheduler task slot when a task exits or
    /// faults, before the process record is reaped. Clearing the stale task
    /// identifier keeps a later reused scheduler slot from being mistaken for
    /// this zombie's slot. A running process cannot detach its task; clear the
    /// live execution state first by recording the exit or fault.
    pub fn detach_task(&mut self, pid: u64) -> Result<(), ProcessError> {
        let entry = self.entry_mut(pid)?;

        if entry.state == ProcessState::Running {
            return Err(ProcessError::InvalidState);
        }

        entry.task_id = 0;
        Ok(())
    }

    /// Returns the number of live process records.
    pub const fn live_count(&self) -> usize {
        self.live
    }

    /// Returns the next identifier that `create` will use.
    pub const fn next_pid(&self) -> u64 {
        self.next_pid
    }

    fn entry_mut(&mut self, pid: u64) -> Result<&mut ProcessEntry, ProcessError> {
        self.entries
            .iter_mut()
            .find(|entry| entry.state.is_live() && entry.pid == pid)
            .ok_or(ProcessError::MissingProcess)
    }
}

impl Default for ProcessTable {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running_process(table: &mut ProcessTable, task_id: u8) -> u64 {
        let handle = table.create().expect("a free slot");
        table.mark_ready(handle.pid, task_id).expect("ready");
        table.start(handle.pid).expect("running");
        handle.pid
    }

    #[test]
    fn a_new_table_is_empty() {
        let table = ProcessTable::new();

        assert_eq!(table.live_count(), 0);
        assert_eq!(table.next_pid(), FIRST_PID);
        assert_eq!(table.state(1), ProcessState::Empty);
    }

    #[test]
    fn assigns_monotonic_identifiers() {
        let mut table = ProcessTable::new();

        let first = table.create().unwrap();
        let second = table.create().unwrap();

        assert_eq!(first.pid, 1);
        assert_eq!(second.pid, 2);
        assert_eq!(table.next_pid(), 3);
        assert_eq!(table.live_count(), 2);
    }

    #[test]
    fn reuses_a_free_slot_but_not_a_pid() {
        let mut table = ProcessTable::new();
        let first = table.create().unwrap();

        table.destroy(first.pid).unwrap();
        let second = table.create().unwrap();

        assert_eq!(first.slot, second.slot);
        assert_ne!(first.pid, second.pid);
    }

    #[test]
    fn fills_the_table_then_rejects_more() {
        let mut table = ProcessTable::new();

        for _ in 0..MAX_PROCESSES {
            table.create().unwrap();
        }

        assert_eq!(table.create(), Err(ProcessError::TableFull));
    }

    #[test]
    fn follows_the_normal_lifecycle() {
        let mut table = ProcessTable::new();
        let handle = table.create().unwrap();

        assert_eq!(table.state(handle.pid), ProcessState::Created);
        table.mark_ready(handle.pid, 4).unwrap();
        assert_eq!(table.state(handle.pid), ProcessState::Ready);
        table.start(handle.pid).unwrap();
        assert_eq!(table.state(handle.pid), ProcessState::Running);
        table.exit(handle.pid, 7).unwrap();
        assert_eq!(table.state(handle.pid), ProcessState::Exited);
        assert_eq!(table.get(handle.pid).unwrap().exit_code, 7);
        table.destroy(handle.pid).unwrap();
        assert_eq!(table.state(handle.pid), ProcessState::Empty);
        assert_eq!(table.live_count(), 0);
    }

    #[test]
    fn records_a_fault_status() {
        let mut table = ProcessTable::new();
        let pid = running_process(&mut table, 4);

        table.fault(pid, 14).unwrap();

        assert_eq!(table.state(pid), ProcessState::Faulted);
        assert_eq!(table.get(pid).unwrap().exit_code, FAULT_EXIT_BASE | 14);
        assert_eq!(table.get(pid).unwrap().fault_vector, 14);
    }

    #[test]
    fn cannot_start_before_ready() {
        let mut table = ProcessTable::new();
        let handle = table.create().unwrap();

        assert_eq!(table.start(handle.pid), Err(ProcessError::InvalidState));
    }

    #[test]
    fn cannot_exit_before_running() {
        let mut table = ProcessTable::new();
        let handle = table.create().unwrap();

        assert_eq!(table.exit(handle.pid, 0), Err(ProcessError::InvalidState));
    }

    #[test]
    fn cannot_fault_before_running() {
        let mut table = ProcessTable::new();
        let handle = table.create().unwrap();

        assert_eq!(table.fault(handle.pid, 14), Err(ProcessError::InvalidState));
    }

    #[test]
    fn cannot_destroy_a_running_process() {
        let mut table = ProcessTable::new();
        let pid = running_process(&mut table, 4);

        assert_eq!(table.destroy(pid), Err(ProcessError::InvalidState));
        assert_eq!(table.state(pid), ProcessState::Running);
    }

    #[test]
    fn cannot_restart_a_finished_process() {
        let mut table = ProcessTable::new();
        let pid = running_process(&mut table, 4);

        table.exit(pid, 0).unwrap();

        assert_eq!(table.start(pid), Err(ProcessError::InvalidState));
    }

    #[test]
    fn rejects_a_missing_process() {
        let mut table = ProcessTable::new();

        assert_eq!(table.start(99), Err(ProcessError::MissingProcess));
        assert_eq!(table.exit(99, 0), Err(ProcessError::MissingProcess));
        assert_eq!(table.destroy(99), Err(ProcessError::MissingProcess));
    }

    #[test]
    fn rejects_a_zero_task_identifier() {
        let mut table = ProcessTable::new();
        let handle = table.create().unwrap();

        assert_eq!(
            table.mark_ready(handle.pid, 0),
            Err(ProcessError::MissingTask)
        );
    }

    #[test]
    fn cannot_mark_ready_twice() {
        let mut table = ProcessTable::new();
        let handle = table.create().unwrap();

        table.mark_ready(handle.pid, 4).unwrap();

        assert_eq!(
            table.mark_ready(handle.pid, 5),
            Err(ProcessError::InvalidState)
        );
    }

    #[test]
    fn a_faulted_process_can_be_destroyed() {
        let mut table = ProcessTable::new();
        let pid = running_process(&mut table, 4);

        table.fault(pid, 13).unwrap();
        assert_eq!(table.destroy(pid), Ok(()));
        assert_eq!(table.live_count(), 0);
    }

    #[test]
    fn cannot_destroy_a_process_twice() {
        let mut table = ProcessTable::new();
        let handle = table.create().unwrap();

        assert_eq!(table.destroy(handle.pid), Ok(()));
        assert_eq!(table.destroy(handle.pid), Err(ProcessError::MissingProcess));
        assert_eq!(table.live_count(), 0);
    }

    #[test]
    fn an_unstarted_process_can_be_destroyed() {
        let mut table = ProcessTable::new();
        let handle = table.create().unwrap();

        assert_eq!(table.destroy(handle.pid), Ok(()));
    }

    #[test]
    fn returns_task_identifiers() {
        let mut table = ProcessTable::new();
        let handle = table.create().unwrap();

        assert_eq!(table.task_id(handle.pid), None);
        table.mark_ready(handle.pid, 4).unwrap();
        assert_eq!(table.task_id(handle.pid), Some(4));
        table.detach_task(handle.pid).unwrap();
        assert_eq!(table.task_id(handle.pid), None);
    }

    #[test]
    fn detaches_only_non_running_tasks_and_preserves_wait_status() {
        let mut table = ProcessTable::new();
        let parent = table.create().unwrap();
        let child = table.create_child(parent.pid).unwrap();
        table.mark_ready(child.pid, 3).unwrap();
        table.start(child.pid).unwrap();

        assert_eq!(
            table.detach_task(child.pid),
            Err(ProcessError::InvalidState)
        );
        assert_eq!(table.task_id(child.pid), Some(3));

        table.exit(child.pid, 55).unwrap();
        assert_eq!(table.task_id(child.pid), Some(3));
        table.detach_task(child.pid).unwrap();
        assert_eq!(table.task_id(child.pid), None);
        assert_eq!(table.wait_status(parent.pid, child.pid), Ok(Some(55)));

        table.destroy(child.pid).unwrap();
        let reused = table.create_child(parent.pid).unwrap();
        assert_eq!(reused.slot, child.slot);
        assert_eq!(table.task_id(reused.pid), None);
        table.mark_ready(reused.pid, 3).unwrap();
        assert_eq!(table.task_id(reused.pid), Some(3));
        table.destroy(reused.pid).unwrap();
        table.destroy(parent.pid).unwrap();
        assert_eq!(table.live_count(), 0);
    }

    #[test]
    fn repeated_cycles_with_detached_tasks_do_not_exhaust_slots() {
        let mut table = ProcessTable::new();

        for round in 0..64u64 {
            let parent = table.create().unwrap();
            let child = table.create_child(parent.pid).unwrap();
            let grandchild = table.create_child(child.pid).unwrap();

            table.mark_ready(parent.pid, 1).unwrap();
            table.start(parent.pid).unwrap();
            table.mark_ready(child.pid, 2).unwrap();
            table.start(child.pid).unwrap();
            table.mark_ready(grandchild.pid, 3).unwrap();
            table.start(grandchild.pid).unwrap();

            table.exit(parent.pid, 88).unwrap();
            table.exit(child.pid, 0).unwrap();
            table.exit(grandchild.pid, 0).unwrap();

            let mut descendants = [0u64; MAX_PROCESSES];
            let count = table.collect_descendants(parent.pid, &mut descendants);
            assert_eq!(count, 2);

            for pid in descendants.iter().take(count).copied() {
                table.detach_task(pid).unwrap();
                assert_eq!(table.task_id(pid), None);
                table.destroy(pid).unwrap();
            }

            table.detach_task(parent.pid).unwrap();
            assert_eq!(table.task_id(parent.pid), None);
            table.destroy(parent.pid).unwrap();
            assert_eq!(table.live_count(), 0);
            assert_eq!(table.get_slot(0), None);
            assert_eq!(table.get_slot(1), None);
            assert_eq!(table.get_slot(2), None);
            assert!(parent.pid > round);
        }
    }

    #[test]
    fn tracks_parent_and_wait_status() {
        let mut table = ProcessTable::new();
        let parent = table.create().unwrap();
        let child = table.create_child(parent.pid).unwrap();

        assert_eq!(table.parent_pid(parent.pid), Some(0));
        assert_eq!(table.parent_pid(child.pid), Some(parent.pid));
        assert_eq!(table.wait_status(parent.pid, child.pid), Ok(None));

        table.mark_ready(child.pid, 4).unwrap();
        table.start(child.pid).unwrap();
        table.exit(child.pid, 23).unwrap();

        assert_eq!(table.wait_status(parent.pid, child.pid), Ok(Some(23)));
        assert_eq!(
            table.wait_status(parent.pid, parent.pid),
            Err(ProcessError::NotAChild)
        );
    }

    #[test]
    fn rejects_a_missing_or_finished_parent() {
        let mut table = ProcessTable::new();

        assert_eq!(table.create_child(99), Err(ProcessError::InvalidParent));

        let parent = table.create().unwrap();
        let child = table.create_child(parent.pid).unwrap();
        table.mark_ready(child.pid, 4).unwrap();
        table.start(child.pid).unwrap();
        table.exit(child.pid, 1).unwrap();

        assert_eq!(
            table.create_child(child.pid),
            Err(ProcessError::InvalidParent)
        );
    }

    #[test]
    fn destroying_a_parent_with_live_children_is_rejected() {
        let mut table = ProcessTable::new();
        let parent = table.create().unwrap();
        let child = table.create_child(parent.pid).unwrap();

        assert_eq!(table.destroy(parent.pid), Err(ProcessError::HasChildren));
        assert_eq!(table.state(parent.pid), ProcessState::Created);
        assert_eq!(table.parent_pid(child.pid), Some(parent.pid));

        table.destroy(child.pid).unwrap();
        table.destroy(parent.pid).unwrap();
        assert_eq!(table.live_count(), 0);
    }

    #[test]
    fn collects_descendants_including_grandchildren() {
        let mut table = ProcessTable::new();
        let parent = table.create().unwrap();
        let child = table.create_child(parent.pid).unwrap();
        let grandchild = table.create_child(child.pid).unwrap();
        let sibling = table.create_child(parent.pid).unwrap();
        let mut output = [0u64; MAX_PROCESSES];

        let count = table.collect_descendants(parent.pid, &mut output);

        assert_eq!(count, 3);
        assert!(output[..count].contains(&child.pid));
        assert!(output[..count].contains(&grandchild.pid));
        assert!(output[..count].contains(&sibling.pid));
        let grandchild_index = output[..count]
            .iter()
            .position(|pid| *pid == grandchild.pid)
            .unwrap();
        let child_index = output[..count]
            .iter()
            .position(|pid| *pid == child.pid)
            .unwrap();
        assert!(grandchild_index < child_index);
        assert_eq!(table.collect_descendants(child.pid, &mut output), 1);
        assert_eq!(output[0], grandchild.pid);
        assert_eq!(table.collect_descendants(grandchild.pid, &mut output), 0);
        assert_eq!(table.collect_descendants(99, &mut output), 0);
        assert_eq!(table.collect_descendants(0, &mut output), 0);
        assert_eq!(table.collect_descendants(parent.pid, &mut []), 0);
    }

    #[test]
    fn returns_exact_parent_pid_for_live_and_reused_slots() {
        let mut table = ProcessTable::new();
        let parent = table.create().unwrap();
        let first = table.create_child(parent.pid).unwrap();

        assert_eq!(table.parent_pid(parent.pid), Some(0));
        assert_eq!(table.parent_pid(first.pid), Some(parent.pid));
        assert_eq!(table.parent_pid(first.pid + 1000), None);

        table.mark_ready(first.pid, 2).unwrap();
        table.start(first.pid).unwrap();
        table.exit(first.pid, 31).unwrap();
        assert_eq!(table.parent_pid(first.pid), Some(parent.pid));
        assert_eq!(table.wait_status(parent.pid, first.pid), Ok(Some(31)));
        table.destroy(first.pid).unwrap();

        assert_eq!(table.parent_pid(first.pid), None);
        assert_eq!(table.task_id(first.pid), None);
        assert_eq!(
            table.wait_status(parent.pid, first.pid),
            Err(ProcessError::MissingProcess)
        );

        let second = table.create_child(parent.pid).unwrap();

        assert_eq!(second.slot, first.slot);
        assert_ne!(second.pid, first.pid);
        assert_eq!(table.parent_pid(second.pid), Some(parent.pid));
        assert_eq!(
            table.wait_status(parent.pid, first.pid),
            Err(ProcessError::MissingProcess)
        );
        assert_eq!(table.wait_status(parent.pid, second.pid), Ok(None));

        table.mark_ready(second.pid, 2).unwrap();
        assert_eq!(table.task_id(second.pid), Some(2));
        table.destroy(second.pid).unwrap();
        table.destroy(parent.pid).unwrap();
        assert_eq!(table.live_count(), 0);

        let replacement = table.create().unwrap();
        assert_eq!(replacement.slot, parent.slot);
        assert_ne!(replacement.pid, parent.pid);
        assert_eq!(table.parent_pid(replacement.pid), Some(0));
        assert_eq!(table.parent_pid(parent.pid), None);
    }

    #[test]
    fn wait_status_rejects_invalid_exited_and_missing_records() {
        let mut table = ProcessTable::new();
        let parent = table.create().unwrap();
        let child = table.create_child(parent.pid).unwrap();

        assert_eq!(
            table.wait_status(0, child.pid),
            Err(ProcessError::InvalidParent)
        );
        assert_eq!(
            table.wait_status(99, child.pid),
            Err(ProcessError::InvalidParent)
        );
        assert_eq!(
            table.wait_status(parent.pid, 99),
            Err(ProcessError::MissingProcess)
        );
        assert_eq!(
            table.wait_status(parent.pid, parent.pid),
            Err(ProcessError::NotAChild)
        );
        assert_eq!(table.wait_status(parent.pid, child.pid), Ok(None));

        table.mark_ready(child.pid, 2).unwrap();
        table.start(child.pid).unwrap();
        table.fault(child.pid, 14).unwrap();
        assert_eq!(
            table.wait_status(parent.pid, child.pid),
            Ok(Some(FAULT_EXIT_BASE | 14))
        );

        table.mark_ready(parent.pid, 1).unwrap();
        table.start(parent.pid).unwrap();
        table.exit(parent.pid, 88).unwrap();
        assert_eq!(
            table.wait_status(parent.pid, child.pid),
            Err(ProcessError::InvalidParent)
        );
        assert_eq!(table.parent_pid(child.pid), Some(parent.pid));
        assert_eq!(
            table.create_child(parent.pid),
            Err(ProcessError::InvalidParent)
        );
        assert_eq!(table.destroy(parent.pid), Err(ProcessError::HasChildren));
        assert_eq!(
            table.collect_descendants(parent.pid, &mut [0; MAX_PROCESSES]),
            1
        );

        table.destroy(child.pid).unwrap();
        table.destroy(parent.pid).unwrap();
        assert_eq!(table.live_count(), 0);
    }

    #[test]
    fn repeated_parent_child_lifecycle_reuses_slots_without_exhaustion() {
        let mut table = ProcessTable::new();
        let mut previous_parent = 0;

        for _round in 0..32u64 {
            let parent = table.create().unwrap();
            let child = table.create_child(parent.pid).unwrap();
            let grandchild = table.create_child(child.pid).unwrap();

            assert!(parent.pid > previous_parent);
            assert_eq!(parent.slot, 0);
            assert_eq!(child.slot, 1);
            assert_eq!(grandchild.slot, 2);
            assert_eq!(table.parent_pid(child.pid), Some(parent.pid));

            table.mark_ready(parent.pid, 1).unwrap();
            table.start(parent.pid).unwrap();
            table.mark_ready(child.pid, 2).unwrap();
            table.start(child.pid).unwrap();
            table.mark_ready(grandchild.pid, 3).unwrap();
            table.start(grandchild.pid).unwrap();

            // The kernel marks a blocked descendant exited before teardown.
            table.exit(parent.pid, 88).unwrap();
            table.exit(child.pid, 0).unwrap();
            table.exit(grandchild.pid, 0).unwrap();

            let mut descendants = [0u64; MAX_PROCESSES];
            let count = table.collect_descendants(parent.pid, &mut descendants);
            assert_eq!(count, 2);

            for pid in descendants.iter().take(count).copied() {
                table.destroy(pid).unwrap();
            }
            table.destroy(parent.pid).unwrap();
            assert_eq!(table.live_count(), 0);
            assert_eq!(table.task_id(child.pid), None);
            assert_eq!(table.task_id(grandchild.pid), None);
            previous_parent = parent.pid;
        }
    }

    #[test]
    fn reports_clear_errors() {
        for error in [
            ProcessError::TableFull,
            ProcessError::MissingProcess,
            ProcessError::InvalidState,
            ProcessError::MissingTask,
            ProcessError::IdExhausted,
            ProcessError::InvalidParent,
            ProcessError::NotAChild,
            ProcessError::HasChildren,
        ] {
            assert!(!error.description().is_empty());
        }
    }

    #[test]
    fn the_default_table_is_empty() {
        let table = ProcessTable::default();

        assert_eq!(table.live_count(), 0);
    }
}
