//! Native NOVA installer policy core.
//!
//! This crate is `no_std`, allocation-free and contains no disk or syscall
//! access. It holds the bounded, host-testable policy used by the native
//! installer: preflight checks, explicit disk selection, guided/manual
//! partitioning, profiles, destructive confirmation and the installation
//! state machine.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod disk;
pub mod engine;
pub mod layout;
pub mod plan;
pub mod preflight;
pub mod profiles;
pub mod stream;

/// Shared bounded error type for installer policy operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallError {
    /// A supplied value or buffer length is invalid.
    InvalidArgument,
    /// A required disk or entry is not selected.
    NotSelected,
    /// The target or component is unsupported.
    Unsupported,
    /// Capacity or size constraints are not met.
    TooSmall,
    /// Partitions overlap or cover the same role twice.
    Overlap,
    /// Partition alignment or geometry is invalid.
    Misaligned,
    /// The ESP requirement is missing or invalid.
    InvalidEsp,
    /// A protected core component was deselected.
    CoreComponent,
    /// A selected component has a missing dependency.
    MissingDependency,
    /// A destructive confirmation phrase did not match.
    ConfirmationMismatch,
    /// The requested transition is not valid in the current state.
    InvalidState,
    /// The operation is unsafe during an active stage.
    Busy,
    /// Verification has not completed successfully.
    VerificationRequired,
    /// A fixed-capacity collection is full.
    Capacity,
}

pub use disk::{
    DiskBus, DiskCatalog, DiskTarget, MAX_DISK_MODEL, MAX_DISKS, MAX_PARTITIONS_PER_DISK, OsMarker,
    PartitionEntry, PartitionKind,
};
pub use engine::{
    InstallEngineError, InstallFile, InstallPartitionReport, InstallReport, install_to_disk,
};
pub use layout::{
    FsKind, LayoutPlan, LayoutRequest, PartitionRole, PartitionSpec, SECTOR_BYTES,
    default_layout_request, guided_layout, validate_manual_layout,
};
pub use plan::{
    CancelOutcome, CompletionActions, FailureReport, InstallSession, InstallStage,
    OperationOutcome, ReinstallPolicy, StageProgress, StageState,
};
pub use preflight::{
    CheckResult, CheckSeverity, CpuProfile, PreflightInput, PreflightReport, evaluate_preflight,
};
pub use profiles::{
    Component, ComponentInfo, DriverChoice, MAX_COMPONENTS, PROFILE_COUNT, Profile, Selection,
    component_info, profile_components, profile_description, validate_driver_choice,
    validate_selection,
};
pub use stream::{
    FatStreamSource, STREAM_CHUNK_BYTES, SliceStreamSource, StreamInstallFile, StreamSource,
    install_to_disk_streaming,
};
