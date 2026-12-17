//! Host-testable wait descriptors and keyboard wait policy.
//!
//! The kernel stores one fixed wait descriptor per scheduler slot. Keeping the
//! matching and completion decisions here lets host tests cover stale wakes,
//! copy failures, ownership revocation, and re-blocking without hardware.

use crate::TaskState;

/// What one blocked or sleeping task is waiting for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WaitDescriptor {
    /// The task is not waiting for an event.
    None,
    /// The task waits for one child process to exit or fault.
    ChildExit {
        /// Process identifier of the child.
        child_pid: u64,
    },
    /// The task waits for one keyboard event at a validated destination.
    KeyboardInput {
        /// User virtual address of the destination buffer.
        address: u64,
    },
    /// The task waits until a monotonic tick deadline.
    Timed {
        /// Inclusive deadline in scheduler ticks.
        deadline: u64,
    },
    /// The task waits to deliver a one-way IPC message to an endpoint.
    IpcSend {
        /// Kernel endpoint identifier.
        endpoint_id: u32,
        /// Inclusive scheduler tick deadline, or zero for no timeout.
        deadline: u64,
    },
    /// The task waits to deliver a synchronous call request to an endpoint.
    IpcCall {
        /// Kernel endpoint identifier.
        endpoint_id: u32,
        /// Inclusive scheduler tick deadline, or zero for no timeout.
        deadline: u64,
    },
    /// The task waits to receive a message from an endpoint.
    IpcReceive {
        /// Kernel endpoint identifier.
        endpoint_id: u32,
        /// Inclusive scheduler tick deadline, or zero for no timeout.
        deadline: u64,
    },
    /// The task waits for a one-shot reply to its IPC call.
    IpcReply {
        /// Kernel reply object identifier.
        reply_id: u32,
        /// Inclusive scheduler tick deadline, or zero for no timeout.
        deadline: u64,
    },
}

impl WaitDescriptor {
    /// Returns true when this wait targets the given child process.
    pub const fn matches_child(self, child_pid: u64) -> bool {
        matches!(self, Self::ChildExit { child_pid: waited } if waited == child_pid)
    }

    /// Returns the keyboard destination address, or `None` for other waits.
    pub const fn keyboard_address(self) -> Option<u64> {
        match self {
            Self::KeyboardInput { address } => Some(address),
            _ => None,
        }
    }

    /// Returns the timed wait deadline, or `None` for other waits.
    ///
    /// An IPC wait with no timeout returns `Some(0)` so callers can distinguish
    /// it from a non-IPC wait while still treating zero as unbounded.
    pub const fn deadline(self) -> Option<u64> {
        match self {
            Self::Timed { deadline }
            | Self::IpcSend { deadline, .. }
            | Self::IpcCall { deadline, .. }
            | Self::IpcReceive { deadline, .. }
            | Self::IpcReply { deadline, .. } => Some(deadline),
            _ => None,
        }
    }

    /// Returns true when this is an IPC wait descriptor.
    pub const fn is_ipc(self) -> bool {
        matches!(
            self,
            Self::IpcSend { .. }
                | Self::IpcCall { .. }
                | Self::IpcReceive { .. }
                | Self::IpcReply { .. }
        )
    }
}

/// Decision made when a resumed task finishes or repeats a keyboard wait.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KeyboardWaitDecision {
    /// The event was copied and popped; clear the wait and resume.
    Complete,
    /// Access failed; clear the wait, return an error, and keep the event queued.
    FaultKeepEvent,
    /// The task no longer owns the keyboard; clear the wait and return permission error.
    Permission,
    /// The process or address space is not valid; do not resume this task.
    State,
    /// The owner is still valid but the queue is empty; keep the wait and block again.
    ReBlock,
}

/// Returns true only for the exact live blocked keyboard owner.
pub const fn keyboard_wake_matches(
    slot_used: bool,
    slot_pid: u64,
    owner_pid: u64,
    wait: WaitDescriptor,
    state: TaskState,
) -> bool {
    slot_used
        && owner_pid != 0
        && slot_pid == owner_pid
        && matches!(wait, WaitDescriptor::KeyboardInput { .. })
        && matches!(state, TaskState::Blocked)
}

/// Chooses the keyboard wait completion action from validated facts.
///
/// The order is intentional: authority and process state are checked before
/// destination access, and a copy failure keeps the event queued while an
/// empty queue re-blocks only a still-valid owner.
pub const fn keyboard_completion_decision(
    owner_matches: bool,
    process_running: bool,
    space_valid: bool,
    range_valid: bool,
    event_available: bool,
    copy_ok: bool,
) -> KeyboardWaitDecision {
    if !owner_matches {
        return KeyboardWaitDecision::Permission;
    }

    if !process_running || !space_valid {
        return KeyboardWaitDecision::State;
    }

    if !range_valid {
        return KeyboardWaitDecision::FaultKeepEvent;
    }

    if !event_available {
        return KeyboardWaitDecision::ReBlock;
    }

    if !copy_ok {
        return KeyboardWaitDecision::FaultKeepEvent;
    }

    KeyboardWaitDecision::Complete
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_match_only_their_own_wait() {
        let none = WaitDescriptor::None;
        let child = WaitDescriptor::ChildExit { child_pid: 7 };
        let keyboard = WaitDescriptor::KeyboardInput {
            address: 0x6000_1000,
        };
        let timed = WaitDescriptor::Timed { deadline: 42 };
        let ipc = WaitDescriptor::IpcReceive {
            endpoint_id: 3,
            deadline: 0,
        };

        assert!(!none.matches_child(7));
        assert!(child.matches_child(7));
        assert!(!child.matches_child(8));
        assert_eq!(keyboard.keyboard_address(), Some(0x6000_1000));
        assert_eq!(child.keyboard_address(), None);
        assert_eq!(timed.deadline(), Some(42));
        assert_eq!(keyboard.deadline(), None);
        assert_eq!(ipc.deadline(), Some(0));
        assert!(ipc.is_ipc());
        assert!(ipc.is_ipc());
        assert!(!keyboard.is_ipc());
        assert!(!timed.is_ipc());
    }

    #[test]
    fn keyboard_wake_matches_only_the_exact_blocked_owner() {
        let wait = WaitDescriptor::KeyboardInput { address: 0x1000 };

        assert!(keyboard_wake_matches(true, 4, 4, wait, TaskState::Blocked));
        assert!(!keyboard_wake_matches(
            false,
            4,
            4,
            wait,
            TaskState::Blocked
        ));
        assert!(!keyboard_wake_matches(true, 4, 0, wait, TaskState::Blocked));
        assert!(!keyboard_wake_matches(true, 4, 5, wait, TaskState::Blocked));
        assert!(!keyboard_wake_matches(
            true,
            4,
            4,
            WaitDescriptor::None,
            TaskState::Blocked
        ));
        assert!(!keyboard_wake_matches(
            true,
            4,
            4,
            WaitDescriptor::Timed { deadline: 1 },
            TaskState::Blocked
        ));
        assert!(!keyboard_wake_matches(true, 4, 4, wait, TaskState::Ready));
        assert!(!keyboard_wake_matches(
            true,
            4,
            4,
            wait,
            TaskState::Sleeping
        ));
    }

    #[test]
    fn keyboard_completion_checks_authority_then_state_then_buffer_then_queue() {
        assert_eq!(
            keyboard_completion_decision(false, false, false, false, false, false),
            KeyboardWaitDecision::Permission
        );
        assert_eq!(
            keyboard_completion_decision(true, false, false, true, true, true),
            KeyboardWaitDecision::State
        );
        assert_eq!(
            keyboard_completion_decision(true, true, false, true, true, true),
            KeyboardWaitDecision::State
        );
        assert_eq!(
            keyboard_completion_decision(true, true, true, false, true, true),
            KeyboardWaitDecision::FaultKeepEvent
        );
        assert_eq!(
            keyboard_completion_decision(true, true, true, true, false, true),
            KeyboardWaitDecision::ReBlock
        );
        assert_eq!(
            keyboard_completion_decision(true, true, true, true, true, false),
            KeyboardWaitDecision::FaultKeepEvent
        );
        assert_eq!(
            keyboard_completion_decision(true, true, true, true, true, true),
            KeyboardWaitDecision::Complete
        );
    }
}
