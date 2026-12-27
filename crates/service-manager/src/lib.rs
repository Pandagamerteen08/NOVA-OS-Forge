//! NOVA service-manager policy core.
//!
//! This crate is `no_std`, allocation-free and contains no OS or hardware
//! access. It owns service manifests, dependency planning, lifecycle and
//! restart policy, stop ordering, capability brokering, administrative controls,
//! update/rollback plans, quotas and status summaries. The ring-3 service
//! manager executable and kernel supervision live outside this crate.

#![no_std]

#[cfg(test)]
extern crate std;

pub mod broker;
pub mod discovery;
pub mod graph;
pub mod handles;
pub mod ids;
pub mod manifest;
pub mod orchestrator;
pub mod policy;
pub mod runtime;

/// Maximum service definitions in one graph.
pub const MAX_SERVICES: usize = 32;
/// Maximum startup stages in one plan.
pub const MAX_STAGES: usize = 24;
/// Maximum services in one parallel stage.
pub const MAX_STAGE_SERVICES: usize = 16;
/// Maximum capability grants held by one broker.
pub const MAX_GRANTS: usize = 64;

/// Time budget for one service start attempt.
pub const ATTEMPT_TIMEOUT_MS: u64 = 10_000;
/// Maximum attempts within one start cycle before restart policy applies.
pub const MAX_ATTEMPTS_PER_START: u8 = 2;
/// Startup duration that triggers the slow-start warning.
pub const SLOW_START_WARNING_MS: u64 = 25_000;
/// Backoff before each of the three permitted restarts.
pub const RESTART_BACKOFF_MS: [u64; 3] = [1_000, 2_000, 4_000];
/// Maximum automatic restarts before a service is marked Failed.
pub const MAX_RESTARTS: u8 = 3;
/// Continuous ready time after which the restart counter resets.
pub const STABLE_RUN_MS: u64 = 30_000;
/// Maximum optional-manifest input length.
pub const MAX_MANIFEST_BYTES: usize = 4096;
/// Maximum lines in one optional service manifest.
pub const MAX_MANIFEST_LINES: usize = 64;
/// Maximum signed service package size represented in the update plan.
pub const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;

/// Errors shared by the service-manager policy modules.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceError {
    /// A service identifier is malformed or too long.
    InvalidId,
    /// A semantic version is malformed.
    InvalidVersion,
    /// A caller supplied argument is invalid.
    InvalidInput,
    /// A fixed-capacity collection is full.
    Capacity,
    /// A service with the same identifier already exists.
    DuplicateService,
    /// A dependency appears twice in one definition.
    DuplicateDependency,
    /// A referenced dependency is not registered.
    MissingDependency,
    /// The dependency graph contains a cycle.
    DependencyCycle,
    /// The service is not registered.
    UnknownService,
    /// The lifecycle transition is not allowed from the current state.
    InvalidState,
    /// The operation cannot start because the service is already active.
    AlreadyActive,
    /// A protected critical service cannot be disabled or removed.
    ProtectedService,
    /// The principal is not allowed to perform the operation.
    PermissionDenied,
    /// A high-risk action needs explicit confirmation.
    RiskConfirmationRequired,
    /// A manifest is malformed, incomplete or inconsistent.
    InvalidManifest,
    /// A service update is not signed or verified.
    UnverifiedPackage,
    /// The package is missing a valid rollback version.
    RollbackUnavailable,
    /// The target service does not declare the requested capability.
    UndeclaredCapability,
    /// A third-party service cannot obtain a privileged capability.
    Unprivileged,
    /// No explicit grant authorizes this request.
    CapabilityDenied,
    /// The requested capability grant has expired.
    GrantExpired,
    /// A resource limit would be exceeded.
    QuotaExceeded,
    /// A supplied output buffer is too small.
    BufferTooSmall,
    /// The plan or phase sequence is invalid.
    InvalidPlan,
    /// The selected boot service has an invalid trigger/class combination.
    InvalidTrigger,
}

pub use broker::{BrokeredEndpoint, CapabilityBroker, CapabilityGrant, MAX_BROKER_SERVICES};
pub use graph::{
    CRITICAL_SERVICE_IDS, RUNTIME_BOOT_ORDER, RUNTIME_ON_DEMAND_SERVICES, ServiceGraph,
    StartupPlan, StartupStage, builtin_critical_graph, default_optional_manifests,
    runtime_service_graph,
};
pub use ids::{
    Capability, CapabilityList, InstanceMode, MAX_CAPABILITIES, MAX_DEPENDENCIES,
    MAX_SERVICE_ID_BYTES, ServiceClass, ServiceDefinition, ServiceId, ServiceIdList, ServiceOrigin,
    Version, parse_trigger, trigger,
};
pub use manifest::{parse_manifest, parse_manifest_with_origin};
pub use orchestrator::{
    ManagerState, ServiceManager, ServicePort, check_service_limits, is_critical_class,
};
pub use policy::{
    AdminControl, AdminRole, AutostartPolicy, ControlScope, QuotaError, ServiceLimits,
    ServiceUsage, StatusEntry, StatusSummary, UpdatePhase, UpdatePlan, UpdateState,
    authorize_control, can_autostart, check_limits, is_protected_critical, validate_limits,
};
pub use runtime::{
    AttemptOutcome, FailureReason, HealthState, LifecycleState, ServiceRuntime, TickOutcome,
    startup_warning,
};
