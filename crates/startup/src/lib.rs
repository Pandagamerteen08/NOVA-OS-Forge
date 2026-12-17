//! Native NOVA startup policy core.
//!
//! This crate is `no_std`, allocation-free and contains no syscall or hardware
//! access. It provides the shared startup state machine, real service-stage
//! model, timing/deadline tracking, failure screens, boot-attempt policy,
//! startup chime gating, neutral geometric mark motion, handoff rules and an
//! accessible startup snapshot using `nova-ui`.
//!
//! The ring-3 startup executable and supervisor orchestration live outside
//! this crate; startup policy never grants itself service-control authority.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod accessible;
pub mod boot_attempt;
pub mod chime;
pub mod engine;
pub mod failure;
pub mod handoff;
pub mod mark;
pub mod timing;

/// Errors returned by startup policy APIs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StartupError {
    /// A fixed-capacity collection is full.
    Capacity,
    /// A service or hardware entry was not found.
    NotFound,
    /// A duplicate service or hardware entry was rejected.
    Duplicate,
    /// A state transition is not allowed.
    InvalidTransition,
    /// A supplied argument or time value is invalid.
    InvalidArgument,
}

pub use accessible::{build_failure_tree, build_startup_tree};
pub use boot_attempt::{BootAttemptPolicy, BootDecision, BootEntry, BootMenu};
pub use chime::{
    ChimeDecision, ChimePolicy, STARTUP_CHIME_DURATION_MS, STARTUP_CHIME_PATH,
    STARTUP_CHIME_VOLUME_PERCENT,
};
pub use engine::{
    HardwareEntry, HardwareKind, HardwareState, MAX_HARDWARE_ENTRIES, MAX_SERVICES,
    ProgressSummary, ServiceClass, ServiceEntry, ServiceState, StartupEngine, StartupMode,
    StartupPhase,
};
pub use failure::{FailureAction, FailureScreen, action_label_key, blocked_continue_reason};
pub use handoff::{HandoffDecision, HandoffInput, HandoffTarget, decide_handoff};
pub use mark::{
    MARK_MOTION_PERIOD_MS, MARK_VIEWBOX, MarkMotion, MarkPoint, MarkShape, NOVA_MARK_SHAPES,
    mark_motion,
};
pub use timing::{
    DeadlineStatus, FIRST_SCREEN_DEADLINE_MS, STILL_STARTING_WARN_MS, StartupTiming,
    USABLE_SESSION_TARGET_MS,
};
