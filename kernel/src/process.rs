//! Process records, executable loading and address-space ownership.
//!
//! `nova-process` owns the lifecycle table. `arch::x86_64::process` owns the
//! page tables and user-memory checks. This module joins them: it creates a
//! process, loads an in-memory ELF64 image, keeps the address space beside the
//! record, and releases every owned frame after the CPU has left the space.
//!
//! The sequential lifecycle tests create and tear down one address space at a
//! time. The concurrent preemption test in `user_sched` runs two independent
//! ring-3 processes in separate address spaces under timer preemption. NOVA
//! remains a single-processor kernel; SMP and general multitasking APIs are not
//! implemented.

use core::sync::atomic::{AtomicU64, Ordering};

use nova_process::ProcessTable;
pub use nova_process::{MAX_PROCESSES, ProcessError, ProcessHandle, ProcessState};

use crate::arch::x86_64::loader::{self, LoadError, LoadedProgram};
use crate::arch::x86_64::process::{self, AddressSpace, SpaceError, USER_STACK_PAGES};

/// Process table for the boot tests.
static mut PROCESS_TABLE: ProcessTable = ProcessTable::new();

/// Address spaces, indexed by table slot.
static mut SPACES: [AddressSpace; MAX_PROCESSES] = [const { AddressSpace::EMPTY }; MAX_PROCESSES];

/// Process that is currently in ring 3, or zero.
static ACTIVE_PID: AtomicU64 = AtomicU64::new(0);

/// Process identifiers whose failed-creation cleanup must be retried.
///
/// An entry is recorded only when the lifecycle record and address space are
/// still live after cleanup failed. New processes are not served while an
/// entry remains, so a retryable teardown can never be lost or bypassed by
/// slot reuse.
static mut PENDING_CLEANUP: [u64; MAX_PROCESSES] = [0; MAX_PROCESSES];

/// Last fault vector recorded for a user process.
static LAST_FAULT_VECTOR: AtomicU64 = AtomicU64::new(0);

/// Last fault error code recorded for a user process.
static LAST_FAULT_ERROR: AtomicU64 = AtomicU64::new(0);

/// Last fault address recorded for a user process.
static LAST_FAULT_ADDRESS: AtomicU64 = AtomicU64::new(0);

/// A process could not be created or loaded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CreateError {
    /// The lifecycle table rejected the process.
    Table(ProcessError),
    /// The address space could not be created.
    Space(SpaceError),
    /// The executable could not be loaded.
    Load(LoadError),
    /// The space did not keep its shared kernel mappings.
    Verify(SpaceError),
    /// Loading failed and its process/space cleanup is retained for retry.
    Cleanup(SpaceError),
    /// The process-principal record could not be created.
    Principal,
}

impl CreateError {
    /// Returns a short diagnostic for serial output.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Table(error) => error.description(),
            Self::Space(error) => error.description(),
            Self::Load(error) => error.description(),
            Self::Verify(error) => error.description(),
            Self::Cleanup(_) => "process cleanup failed and remains pending",
            Self::Principal => "process principal creation failed",
        }
    }
}

/// Returns the process table.
fn table() -> *mut ProcessTable {
    core::ptr::addr_of_mut!(PROCESS_TABLE)
}

/// Returns the pending-cleanup list pointer.
fn pending_cleanups() -> *mut [u64; MAX_PROCESSES] {
    core::ptr::addr_of_mut!(PENDING_CLEANUP)
}

/// Records one PID whose teardown must be retried.
fn remember_pending_cleanup(pid: u64) {
    if pid == 0 {
        return;
    }

    // Safety: the boot path is single-core and interrupts are disabled around
    // process table mutations.
    unsafe {
        let list = &mut *pending_cleanups();

        if list.contains(&pid) {
            return;
        }

        if let Some(slot) = list.iter_mut().find(|slot| **slot == 0) {
            *slot = pid;
        } else {
            crate::serial::write_line("[PROCESS] Pending cleanup table is full.");
        }
    }
}

/// Removes one PID from the pending-cleanup list.
fn forget_pending_cleanup(pid: u64) {
    if pid == 0 {
        return;
    }

    // Safety: the boot path is single-core and owns the pending list.
    unsafe {
        let list = &mut *pending_cleanups();

        for slot in list.iter_mut() {
            if *slot == pid {
                *slot = 0;
            }
        }
    }
}

/// Returns true when any failed creation still needs teardown.
fn has_pending_cleanups() -> bool {
    // Safety: the boot path is single-core and only reads the static list.
    unsafe { (*pending_cleanups()).iter().any(|pid| *pid != 0) }
}

/// Retries every retained failed-creation teardown.
///
/// Returns true only when no pending process remains. A caller must not serve
/// a new process slot while cleanup is still pending; keeping the failed PID
/// retained is what makes the teardown retryable without losing ownership.
pub fn retry_pending_cleanups() -> bool {
    // Safety: the array is Copy and the boot path owns both statics.
    let pending = unsafe { *pending_cleanups() };

    for pid in pending {
        if pid == 0 {
            continue;
        }

        if try_destroy_cleanup(pid).is_ok() {
            forget_pending_cleanup(pid);
        }
    }

    !has_pending_cleanups()
}

/// Releases any scheduler task state for a finished process, detaches the
/// task identifier and destroys the process and address space.
///
/// This is the shared retry body for failed creation, wait reaping and
/// failed-cleanup retries. A scheduler slot is always cleared before the
/// address space is released, so a later reused task identifier cannot point
/// at a freed process or page table.
fn try_destroy_cleanup(pid: u64) -> Result<(), SpaceError> {
    if unsafe { (*table()).get(pid) }.is_none() {
        return Err(SpaceError::NotMapped);
    }

    if state(pid) == ProcessState::Running {
        return Err(SpaceError::SpaceActive);
    }

    if !crate::user_sched::release_task_for_cleanup(pid) {
        return Err(SpaceError::ReleaseFailed);
    }

    // Handles and IPC state are released on every teardown path, including a
    // failed creation that never had a scheduler task identifier.
    let _ = crate::capability::release_process(pid);
    crate::ipc::release_process(pid);

    destroy(pid)
}

/// Creates and loads one root process from an in-memory ELF64 image.
///
/// On failure the lifecycle record and every frame that the loader allocated
/// are released before the error returns.
pub fn create(image: &[u8]) -> Result<(ProcessHandle, LoadedProgram), CreateError> {
    create_child(image, 0)
}

/// Creates and loads one process under a live parent. A `parent_pid` of zero
/// creates a root process.
pub fn create_child(
    image: &[u8],
    parent_pid: u64,
) -> Result<(ProcessHandle, LoadedProgram), CreateError> {
    create_child_with_stack(image, parent_pid, USER_STACK_PAGES)
}

/// Creates and loads one process with an explicit user stack page count.
///
/// Only the kernel service launcher uses a count other than the ordinary
/// [`USER_STACK_PAGES`] value. The loader still enforces the fixed stack top,
/// segment overlap, and the address-space frame limits.
pub fn create_child_with_stack(
    image: &[u8],
    parent_pid: u64,
    stack_pages: usize,
) -> Result<(ProcessHandle, LoadedProgram), CreateError> {
    create_child_with_stack_and_trust(image, parent_pid, stack_pages, false)
}

/// Creates and loads one process with an explicit principal trust class.
///
/// Only the kernel service launcher passes `trusted_system = true`. Raw user
/// spawns and kernel test roots derive their principal from the parent rule:
/// root images and trusted services receive `System`; other children are
/// unauthenticated or inherit a bound user parent.
pub fn create_child_with_stack_and_trust(
    image: &[u8],
    parent_pid: u64,
    stack_pages: usize,
    trusted_system: bool,
) -> Result<(ProcessHandle, LoadedProgram), CreateError> {
    if !retry_pending_cleanups() {
        return Err(CreateError::Cleanup(SpaceError::ReleaseFailed));
    }

    let handle = unsafe { (*table()).create_child(parent_pid) }.map_err(CreateError::Table)?;
    let slot = handle.slot;
    crate::capability::on_process_created(slot, handle.pid);
    if crate::principal::on_process_created(slot, handle.pid, parent_pid, trusted_system).is_err() {
        return match destroy_for_cleanup(handle.pid) {
            Ok(()) => Err(CreateError::Principal),
            Err(cleanup) => Err(CreateError::Cleanup(cleanup)),
        };
    }

    // Initialize the static slot in place before loading. Failure cleanup
    // then uses the same retryable teardown path as a normal process destroy,
    // so a frame release error keeps the ownership metadata instead of
    // dropping a local AddressSpace value.
    // Safety: the slot is unique and the boot path is single-core.
    let space = unsafe { &mut *core::ptr::addr_of_mut!(SPACES[slot]) };
    if let Err(error) = process::initialize(space) {
        return match destroy_for_cleanup(handle.pid) {
            Ok(()) => Err(CreateError::Space(error)),
            Err(cleanup) => Err(CreateError::Cleanup(cleanup)),
        };
    }
    let loaded = match loader::load_with_stack(space, image, stack_pages) {
        Ok(loaded) => loaded,
        Err(error) => {
            return match destroy_for_cleanup(handle.pid) {
                Ok(()) => Err(CreateError::Load(error)),
                Err(cleanup) => Err(CreateError::Cleanup(cleanup)),
            };
        }
    };

    if let Err(error) = space.verify() {
        return match destroy_for_cleanup(handle.pid) {
            Ok(()) => Err(CreateError::Verify(error)),
            Err(cleanup) => Err(CreateError::Cleanup(cleanup)),
        };
    }

    unsafe {
        crate::serial::write_string("[PROCESS] Created PID ");
        crate::write_number(handle.pid);
        crate::serial::write_string(": entry ");
        crate::write_hex_u64(loaded.entry);
        crate::serial::write_string(", stack ");
        crate::write_hex_u64(loaded.stack_top);
        crate::serial::write_string(", segments ");
        crate::write_number(loaded.segments as u64);
        crate::serial::write_string(", pages ");
        crate::write_number(loaded.pages);
        crate::serial::write_line("");
    }

    Ok((handle, loaded))
}

/// Turns one process into a ready scheduler task.
pub fn mark_ready(pid: u64, task_id: u8) -> Result<(), CreateError> {
    unsafe { (*table()).mark_ready(pid, task_id) }.map_err(CreateError::Table)
}

/// Enters ring 3 and marks the process running.
pub fn begin(pid: u64) -> Result<(), CreateError> {
    unsafe { (*table()).start(pid) }.map_err(CreateError::Table)?;
    ACTIVE_PID.store(pid, Ordering::SeqCst);
    Ok(())
}

/// Records a normal exit for the active process.
pub fn record_exit(code: u64) {
    let pid = ACTIVE_PID.swap(0, Ordering::SeqCst);

    if pid != 0 {
        let _ = unsafe { (*table()).exit(pid, code) };
    }
}

/// Records a user fault and returns the exit status used by the boot test.
pub fn record_fault(
    vector: u64,
    error: u64,
    address: u64,
    instruction_pointer: u64,
) -> Option<u64> {
    LAST_FAULT_VECTOR.store(vector, Ordering::SeqCst);
    LAST_FAULT_ERROR.store(error, Ordering::SeqCst);
    LAST_FAULT_ADDRESS.store(address, Ordering::SeqCst);
    let _ = instruction_pointer;

    let pid = ACTIVE_PID.swap(0, Ordering::SeqCst);

    if pid == 0 {
        return None;
    }

    let _ = unsafe { (*table()).fault(pid, vector) };

    unsafe { (*table()).get(pid) }.map(|entry| entry.exit_code)
}

/// Returns the PID that is currently in ring 3, or zero.
pub fn active_pid() -> u64 {
    ACTIVE_PID.load(Ordering::SeqCst)
}

/// Sets the PID that is currently in ring 3.
///
/// The concurrent user scheduler calls this on every task switch so syscalls
/// validate buffers against the running process address space.
pub fn set_active_pid(pid: u64) {
    ACTIVE_PID.store(pid, Ordering::SeqCst);
}

/// Returns the recorded exit code of one live or finished process.
pub fn exit_code(pid: u64) -> Option<u64> {
    unsafe { (*table()).get(pid) }.map(|entry| entry.exit_code)
}

/// Returns true when a loaded process is in ring 3.
pub fn is_active() -> bool {
    active_pid() != 0
}

/// Returns the process-table slot for one live process record.
pub fn slot_of_pid(pid: u64) -> Option<usize> {
    if pid == 0 {
        return None;
    }
    unsafe { (*table()).slot_of(pid) }
}

/// Returns the live address space of one process.
pub fn space(pid: u64) -> Option<&'static AddressSpace> {
    let slot = unsafe { (*table()).slot_of(pid) }?;

    // Safety: the slot belongs to a live process and only this boot path
    // changes the table.
    let space = unsafe { &*core::ptr::addr_of!(SPACES[slot]) };

    if space.is_empty() { None } else { Some(space) }
}

/// Returns the address space of the process that is in ring 3.
pub fn active_space() -> Option<&'static AddressSpace> {
    space(active_pid())
}

/// Returns the mutable address space of one live process.
///
/// Only kernel syscall handlers running with interrupts disabled on the single
/// processor may call this. The process slot must not be concurrently modified
/// by another kernel path.
pub fn space_mut(pid: u64) -> Option<&'static mut AddressSpace> {
    let slot = unsafe { (*table()).slot_of(pid) }?;

    // Safety: the slot belongs to a live process and the single-core syscall
    // path is the only mutator while interrupts are disabled.
    let space = unsafe { &mut *core::ptr::addr_of_mut!(SPACES[slot]) };

    if space.is_empty() { None } else { Some(space) }
}

/// Returns the lifecycle state of one process.
pub fn state(pid: u64) -> ProcessState {
    unsafe { (*table()).state(pid) }
}

/// Returns the recorded fault vector.
pub fn last_fault_vector() -> u64 {
    LAST_FAULT_VECTOR.load(Ordering::SeqCst)
}

/// Returns the recorded fault error code.
pub fn last_fault_error() -> u64 {
    LAST_FAULT_ERROR.load(Ordering::SeqCst)
}

/// Returns the recorded fault address.
pub fn last_fault_address() -> u64 {
    LAST_FAULT_ADDRESS.load(Ordering::SeqCst)
}

/// Returns the number of live process records.
pub fn live_count() -> usize {
    unsafe { (*table()).live_count() }
}

/// Returns the parent identifier, or zero for a root process.
pub fn parent_pid(pid: u64) -> Option<u64> {
    unsafe { (*table()).parent_pid(pid) }
}

/// Returns the scheduler task identifier assigned to a live process.
pub fn task_id(pid: u64) -> Option<u8> {
    unsafe { (*table()).task_id(pid) }
}

/// Collects every live process that still references one scheduler task.
///
/// Used by scheduler containment so an inconsistent task slot cannot leave a
/// live process record with no scheduler entry. The output is bounded by the
/// process table capacity and returns the number of PIDs written.
pub fn task_owners(task_id: u8, output: &mut [u64; MAX_PROCESSES]) -> usize {
    if task_id == 0 || output.is_empty() {
        return 0;
    }

    // Safety: the boot path is single-core and reads the static table.
    let table = unsafe { &*table() };
    let mut count = 0usize;

    for slot in 0..MAX_PROCESSES {
        let Some(entry) = table.get_slot(slot) else {
            continue;
        };

        if entry.task_id == task_id && count < output.len() {
            output[count] = entry.pid;
            count += 1;
        }
    }

    count
}

/// Clears a finished process's scheduler task identifier.
///
/// The scheduler slot is released before this call; clearing the record's
/// stale identifier prevents a reused task slot from being associated with
/// an already-finished zombie.
pub fn detach_task(pid: u64) -> Result<(), ProcessError> {
    unsafe { (*table()).detach_task(pid) }
}

/// Returns a finished child's status, or `None` while the child is live.
pub fn wait_status(parent_pid: u64, child_pid: u64) -> Result<Option<u64>, ProcessError> {
    unsafe { (*table()).wait_status(parent_pid, child_pid) }
}

/// Collects every live descendant of `ancestor_pid` in post-order.
///
/// The output is ordered so descendants appear before their parents. The
/// kernel's parent-exit cleanup destroys the returned processes in that order.
pub fn descendants(ancestor_pid: u64, output: &mut [u64; MAX_PROCESSES]) -> usize {
    unsafe { (*table()).collect_descendants(ancestor_pid, output) }
}

/// Makes one descendant destroyable after its parent exits or faults.
///
/// A child blocked in `SYS_WAIT` keeps `ProcessState::Running` in the process
/// table even though its scheduler task is `Blocked`. Because this single-core
/// kernel is running the exiting parent, a descendant is never the active
/// ring-3 task. The helper records such a descendant as exited; already
/// destroyable states are left unchanged. Returns false for a missing or
/// running active record so the caller never treats an unknown task as reaped.
pub fn terminate_orphan(pid: u64) -> bool {
    let state = unsafe { (*table()).get(pid).map(|entry| entry.state) };

    match state {
        Some(ProcessState::Running) => unsafe { (*table()).exit(pid, 0) }.is_ok(),
        Some(state) => state.can_destroy(),
        None => false,
    }
}

/// Returns true when a live process still has a live child.
pub fn has_live_children(pid: u64) -> bool {
    unsafe { (*table()).has_live_children(pid) }
}

/// Releases the address space and the process record.
///
/// The caller must first leave ring 3 and return to the kernel root. A running
/// process is rejected: callers must record its exit or fault first. A parent
/// with live children is also rejected before its address space is touched;
/// the parent-exit path must reap the whole descendant subtree first. The
/// address-space slot stays live when a frame release fails, so a later call
/// can retry the teardown. The lifecycle record is removed only after every
/// frame has been released.
pub fn destroy(pid: u64) -> Result<(), SpaceError> {
    if state(pid) == ProcessState::Running {
        return Err(SpaceError::SpaceActive);
    }

    if has_live_children(pid) {
        unsafe {
            crate::serial::write_string("[PROCESS] Destroy refused: live children remain for PID ");
            crate::write_number(pid);
            crate::serial::write_line("");
        }

        return Err(SpaceError::ReleaseFailed);
    }

    let slot = unsafe { (*table()).slot_of(pid) }.ok_or(SpaceError::NotMapped)?;

    // Safety: the slot belongs to this process and the CPU is not using it.
    let space_pointer = unsafe { core::ptr::addr_of_mut!(SPACES[slot]) };
    let space = unsafe { &mut *space_pointer };
    let tables = space.table_frames();
    let frames = space.user_frames();

    // Detach shared-surface mappings before the page tables disappear. The
    // borrowed surface frames are not released with the address space; the
    // shared-surface object releases them when its last reference is gone.
    let (mappings, mapping_count) = space.take_shared_mappings();
    for mapping in mappings.iter().take(mapping_count) {
        crate::shared_surface::release_mapping(mapping.surface_id);
    }

    space.destroy()?;

    // Safety: the address space is fully released and the slot still belongs
    // to this single-core teardown path. Reset clears the live prefixes in
    // place without copying the frame list through the kernel stack.
    unsafe {
        (*space_pointer).reset();
    }

    // The lifecycle record was checked above and the address space is gone, so
    // this removal is the final step and cannot fail for a live record.
    unsafe { (*table()).destroy(pid) }.map_err(|_| SpaceError::ReleaseFailed)?;
    crate::principal::on_process_destroyed(slot);
    forget_pending_cleanup(pid);

    unsafe {
        crate::serial::write_string("[PROCESS] Destroyed PID ");
        crate::write_number(pid);
        crate::serial::write_string(", released ");
        crate::write_number(tables as u64 + frames as u64);
        crate::serial::write_string(" frames.");
        crate::serial::write_line("");
    }

    Ok(())
}

/// Destroys a process after a failed creation or registration attempt.
///
/// If release fails, the PID stays in the pending cleanup list and new
/// creations are refused until a later retry releases every owned frame and
/// removes the lifecycle record.
pub fn destroy_for_cleanup(pid: u64) -> Result<(), SpaceError> {
    match try_destroy_cleanup(pid) {
        Ok(()) => Ok(()),
        Err(error) => {
            if error != SpaceError::NotMapped {
                remember_pending_cleanup(pid);
            }

            Err(error)
        }
    }
}

/// Returns the number of allocated physical frames.
pub fn allocated_frames() -> usize {
    // Safety: the allocator was initialized and this boot path owns it.
    let allocator = unsafe { (&*core::ptr::addr_of!(crate::FRAME_ALLOCATOR)).assume_init_ref() };

    allocator.allocated_frames()
}

/// Aggregate physical-frame statistics for read-only system information.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameStats {
    /// Total managed physical frames.
    pub total_frames: u64,
    /// Currently allocated frames.
    pub allocated_frames: u64,
    /// Currently available frames.
    pub available_frames: u64,
    /// Number of usable physical memory regions.
    pub region_count: u64,
}

/// Returns physical-frame statistics, or `None` before allocator initialization.
///
/// Only aggregate counts are exposed. Frame addresses, bitmap contents and
/// region metadata remain kernel-private.
pub fn frame_stats() -> Option<FrameStats> {
    if !crate::FRAME_ALLOCATOR_READY.load(Ordering::Acquire) {
        return None;
    }

    // Safety: initialization completed before the ready flag was published,
    // and the single-core boot path only mutates the allocator under its lock.
    let allocator = unsafe { (&*core::ptr::addr_of!(crate::FRAME_ALLOCATOR)).assume_init_ref() };

    Some(FrameStats {
        total_frames: allocator.total_frames() as u64,
        allocated_frames: allocator.allocated_frames() as u64,
        available_frames: allocator.available_frames() as u64,
        region_count: allocator.region_count() as u64,
    })
}

/// One safe process record for the read-only process snapshot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessInfoRecord {
    /// Process identifier.
    pub pid: u64,
    /// Parent process identifier, or zero for a root process.
    pub parent_pid: u64,
    /// Exit status or fault-encoded status.
    pub exit_code: u64,
    /// Fault vector for a faulted process, otherwise zero.
    pub fault_vector: u64,
    /// Stable state code: 0 Empty, 1 Created, 2 Ready, 3 Running, 4 Exited, 5 Faulted.
    pub state: u32,
    /// Scheduler task identifier, or zero when none is assigned.
    pub task_id: u32,
}

impl ProcessInfoRecord {
    /// Zero record used for unused snapshot slots.
    pub const EMPTY: Self = Self {
        pid: 0,
        parent_pid: 0,
        exit_code: 0,
        fault_vector: 0,
        state: 0,
        task_id: 0,
    };
}

/// Number of records that fit in the fixed ABI process snapshot.
pub const MAX_SNAPSHOT_RECORDS: usize = nova_syscall::MAX_PROCESS_SNAPSHOT;

/// Bounded snapshot of live process records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessSnapshotData {
    /// Number of populated records.
    pub count: u32,
    /// Fixed ABI snapshot capacity, independent of the process table size.
    pub capacity: u32,
    /// Records in table-slot order; unused entries are zero.
    pub records: [ProcessInfoRecord; MAX_SNAPSHOT_RECORDS],
}

/// Maps a process lifecycle state to its stable ABI code.
const fn process_state_code(state: ProcessState) -> u32 {
    match state {
        ProcessState::Empty => 0,
        ProcessState::Created => 1,
        ProcessState::Ready => 2,
        ProcessState::Running => 3,
        ProcessState::Exited => 4,
        ProcessState::Faulted => 5,
    }
}

/// Returns a bounded snapshot of live process records.
///
/// The syscall entry runs with interrupts disabled on the single processor, so
/// the table cannot change while this snapshot is copied out. No kernel
/// pointers or address-space details are included.
pub fn process_snapshot() -> ProcessSnapshotData {
    let mut records = [ProcessInfoRecord::EMPTY; MAX_SNAPSHOT_RECORDS];
    let mut count = 0usize;
    let table = unsafe { &*table() };

    for slot in 0..MAX_PROCESSES {
        let Some(entry) = table.get_slot(slot) else {
            continue;
        };

        if count >= MAX_SNAPSHOT_RECORDS {
            break;
        }

        records[count] = ProcessInfoRecord {
            pid: entry.pid,
            parent_pid: entry.parent_pid,
            exit_code: entry.exit_code,
            fault_vector: entry.fault_vector,
            state: process_state_code(entry.state),
            task_id: u32::from(entry.task_id),
        };
        count += 1;
    }

    ProcessSnapshotData {
        count: count as u32,
        capacity: MAX_SNAPSHOT_RECORDS as u32,
        records,
    }
}
