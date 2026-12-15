//! Process records, identifiers and lifecycle rules for NOVA.
//!
//! The kernel owns address spaces, executable images and user contexts. This
//! crate owns the small, host-testable part: a fixed table of process records,
//! monotonic identifiers, and the legal state transitions. It does not touch
//! page tables, the scheduler or the CPU.

#![no_std]

/// Number of process slots.
pub const MAX_PROCESSES: usize = 4;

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
    /// kernel address space.
    pub fn destroy(&mut self, pid: u64) -> Result<(), ProcessError> {
        let entry = self.entry_mut(pid)?;

        if !entry.state.can_destroy() {
            return Err(ProcessError::InvalidState);
        }

        let removed_pid = entry.pid;
        *entry = ProcessEntry::EMPTY;
        self.live -= 1;

        // A destroyed parent must not leave live children attached to a
        // reused identifier. They become root processes.
        for child in &mut self.entries {
            if child.state.is_live() && child.parent_pid == removed_pid {
                child.parent_pid = 0;
            }
        }

        Ok(())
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
    fn destroying_a_parent_detaches_live_children() {
        let mut table = ProcessTable::new();
        let parent = table.create().unwrap();
        let child = table.create_child(parent.pid).unwrap();

        table.destroy(parent.pid).unwrap();

        assert_eq!(table.parent_pid(child.pid), Some(0));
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
