//! Administrative controls, update plans, quotas, autostart and status.

use crate::ids::{ServiceClass, ServiceDefinition, ServiceId, ServiceOrigin, Version};
use crate::runtime::{HealthState, LifecycleState, ServiceRuntime};
use crate::{MAX_PACKAGE_BYTES, MAX_SERVICES, ServiceError};

/// Actor role for service control authorization.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdminRole {
    StandardUser,
    Administrator,
}

/// Scope of a requested service control action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlScope {
    OwnSession,
    System,
}

/// Service lifecycle or administrative action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdminControl {
    Start,
    Stop,
    Restart,
    EnableAutostart,
    DisableAutostart,
    Update,
    Rollback,
    Remove,
}

impl AdminControl {
    /// Returns true for disruptive actions that can affect availability.
    pub const fn is_high_risk(self) -> bool {
        matches!(
            self,
            Self::Stop
                | Self::Restart
                | Self::DisableAutostart
                | Self::Update
                | Self::Rollback
                | Self::Remove
        )
    }
}

/// Returns true for core critical services that cannot be disabled or removed.
pub fn is_protected_critical(definition: &ServiceDefinition) -> bool {
    definition.class == ServiceClass::BuiltinCritical
}

/// Authorizes a service control action.
///
/// Critical services cannot be disabled or removed, even by an administrator.
/// System-scope high-risk changes require administrator rights and explicit
/// risk confirmation. Standard users may control only their own session
/// services and cannot update, roll back or remove them.
pub fn authorize_control(
    role: AdminRole,
    scope: ControlScope,
    action: AdminControl,
    definition: &ServiceDefinition,
    risk_confirmed: bool,
) -> Result<(), ServiceError> {
    if scope == ControlScope::System && role != AdminRole::Administrator {
        return Err(ServiceError::PermissionDenied);
    }
    if scope == ControlScope::OwnSession && definition.class != ServiceClass::UserSession {
        return Err(ServiceError::PermissionDenied);
    }
    if is_protected_critical(definition)
        && matches!(
            action,
            AdminControl::DisableAutostart | AdminControl::Remove
        )
    {
        return Err(ServiceError::ProtectedService);
    }
    if scope == ControlScope::OwnSession
        && role == AdminRole::StandardUser
        && matches!(
            action,
            AdminControl::Update | AdminControl::Rollback | AdminControl::Remove
        )
    {
        return Err(ServiceError::PermissionDenied);
    }
    if role == AdminRole::Administrator
        && scope == ControlScope::System
        && action.is_high_risk()
        && !risk_confirmed
    {
        return Err(ServiceError::RiskConfirmationRequired);
    }
    Ok(())
}

/// Per-service resource limits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ServiceLimits {
    pub max_memory_bytes: u64,
    pub max_handles: u16,
    pub max_ipc_payload_bytes: u32,
    pub max_children: u8,
    pub max_diagnostics_bytes: u32,
    pub cpu_percent: u8,
}

impl ServiceLimits {
    /// Conservative limits used for ordinary optional services.
    pub const fn default_optional() -> Self {
        Self {
            max_memory_bytes: 32 * 1024 * 1024,
            max_handles: 256,
            max_ipc_payload_bytes: 4096,
            max_children: 4,
            max_diagnostics_bytes: 64 * 1024,
            cpu_percent: 50,
        }
    }

    /// Limits for critical system services.
    pub const fn critical() -> Self {
        Self {
            max_memory_bytes: 64 * 1024 * 1024,
            max_handles: 512,
            max_ipc_payload_bytes: 4096,
            max_children: 8,
            max_diagnostics_bytes: 256 * 1024,
            cpu_percent: 100,
        }
    }
}

impl Default for ServiceLimits {
    fn default() -> Self {
        Self::default_optional()
    }
}

/// Current resource usage of one service.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct ServiceUsage {
    pub memory_bytes: u64,
    pub handles: u16,
    pub ipc_payload_bytes: u32,
    pub children: u8,
    pub diagnostics_bytes: u32,
    pub cpu_percent: u8,
}

/// Specific quota that would be exceeded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QuotaError {
    InvalidLimits,
    Memory,
    Handles,
    IpcPayload,
    Children,
    Diagnostics,
    Cpu,
}

/// Checks that a limit set is internally valid.
pub fn validate_limits(limits: &ServiceLimits) -> Result<(), ServiceError> {
    if limits.max_memory_bytes == 0
        || limits.max_handles == 0
        || limits.max_ipc_payload_bytes == 0
        || limits.max_ipc_payload_bytes > 65_536
        || limits.max_children > 16
        || limits.max_diagnostics_bytes == 0
        || limits.cpu_percent == 0
        || limits.cpu_percent > 100
    {
        return Err(ServiceError::InvalidInput);
    }
    Ok(())
}

/// Checks one usage snapshot against a limit set.
pub fn check_limits(limits: &ServiceLimits, usage: &ServiceUsage) -> Result<(), QuotaError> {
    validate_limits(limits).map_err(|_| QuotaError::InvalidLimits)?;
    if usage.memory_bytes > limits.max_memory_bytes {
        return Err(QuotaError::Memory);
    }
    if usage.handles > limits.max_handles {
        return Err(QuotaError::Handles);
    }
    if usage.ipc_payload_bytes > limits.max_ipc_payload_bytes {
        return Err(QuotaError::IpcPayload);
    }
    if usage.children > limits.max_children {
        return Err(QuotaError::Children);
    }
    if usage.diagnostics_bytes > limits.max_diagnostics_bytes {
        return Err(QuotaError::Diagnostics);
    }
    if usage.cpu_percent > limits.cpu_percent {
        return Err(QuotaError::Cpu);
    }
    Ok(())
}

/// Policy inputs for autostart and background roles.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct AutostartPolicy {
    pub user_consent: bool,
    pub background_role_declared: bool,
}

/// Returns true when a definition requests autostart.
pub const fn wants_autostart(definition: &ServiceDefinition) -> bool {
    definition.autostart
}

/// Authorizes automatic start for a service definition.
///
/// Built-in critical services start automatically. Optional signed-official
/// services may autostart. Third-party or per-user background autostart needs
/// both explicit user consent and a declared background role.
pub fn can_autostart(
    definition: &ServiceDefinition,
    policy: &AutostartPolicy,
) -> Result<(), ServiceError> {
    if !definition.autostart {
        return Ok(());
    }
    match definition.class {
        ServiceClass::BuiltinCritical => Ok(()),
        ServiceClass::OptionalSystem => {
            if definition.origin == ServiceOrigin::ThirdParty
                && !(policy.user_consent && policy.background_role_declared)
            {
                return Err(ServiceError::PermissionDenied);
            }
            Ok(())
        }
        ServiceClass::UserSession => {
            if !(policy.user_consent && policy.background_role_declared) {
                return Err(ServiceError::PermissionDenied);
            }
            Ok(())
        }
    }
}

/// Ordered phases of a staged service update.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdatePhase {
    Drain,
    Stop,
    Replace,
    Start,
    Verify,
    Commit,
    RollbackStop,
    RollbackReplace,
    RollbackStart,
    Done,
}

/// High-level state of a service update plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdateState {
    Staged,
    InProgress,
    RollingBack,
    Committed,
    RolledBack,
    Failed,
}

/// Bounded staged update plan with drain and rollback phases.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UpdatePlan {
    service_id: ServiceId,
    from_version: Version,
    to_version: Version,
    rollback_version: Version,
    package_bytes: u64,
    signed_package_verified: bool,
    rollback_slot_valid: bool,
    state: UpdateState,
    phase: UpdatePhase,
}

impl UpdatePlan {
    /// Creates a validated update plan.
    ///
    /// The caller must supply verified signature state and a valid previous
    /// slot. Production callers obtain those fields from the native format and
    /// trust-store checks; this policy never treats an unverified package as
    /// staged.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        service_id: ServiceId,
        from_version: Version,
        to_version: Version,
        rollback_version: Version,
        package_bytes: u64,
        signed_package_verified: bool,
        rollback_slot_valid: bool,
    ) -> Result<Self, ServiceError> {
        if service_id.is_empty()
            || from_version == to_version
            || package_bytes == 0
            || package_bytes > MAX_PACKAGE_BYTES
        {
            return Err(ServiceError::InvalidInput);
        }
        if !signed_package_verified {
            return Err(ServiceError::UnverifiedPackage);
        }
        if !rollback_slot_valid || rollback_version >= to_version {
            return Err(ServiceError::RollbackUnavailable);
        }
        Ok(Self {
            service_id,
            from_version,
            to_version,
            rollback_version,
            package_bytes,
            signed_package_verified,
            rollback_slot_valid,
            state: UpdateState::Staged,
            phase: UpdatePhase::Drain,
        })
    }

    pub const fn service_id(&self) -> ServiceId {
        self.service_id
    }

    pub const fn from_version(&self) -> Version {
        self.from_version
    }

    pub const fn to_version(&self) -> Version {
        self.to_version
    }

    pub const fn rollback_version(&self) -> Version {
        self.rollback_version
    }

    pub const fn package_bytes(&self) -> u64 {
        self.package_bytes
    }

    pub const fn signed_package_verified(&self) -> bool {
        self.signed_package_verified
    }

    pub const fn rollback_slot_valid(&self) -> bool {
        self.rollback_slot_valid
    }

    pub const fn state(&self) -> UpdateState {
        self.state
    }

    pub const fn phase(&self) -> UpdatePhase {
        self.phase
    }

    pub const fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            UpdateState::Committed | UpdateState::RolledBack | UpdateState::Failed
        )
    }

    /// Advances one phase, reporting whether that phase succeeded.
    ///
    /// A failure before replacing files ends the plan as Failed. A failure
    /// during replace, start, verify or commit enters explicit rollback phases.
    /// A rollback failure ends as Failed and requires recovery.
    pub fn advance(&mut self, success: bool) -> Result<UpdateState, ServiceError> {
        if self.is_terminal() {
            return Err(ServiceError::InvalidState);
        }
        if self.state == UpdateState::RollingBack {
            if !success {
                self.state = UpdateState::Failed;
                self.phase = UpdatePhase::Done;
                return Ok(self.state);
            }
            self.phase = match self.phase {
                UpdatePhase::RollbackStop => UpdatePhase::RollbackReplace,
                UpdatePhase::RollbackReplace => UpdatePhase::RollbackStart,
                UpdatePhase::RollbackStart => {
                    self.state = UpdateState::RolledBack;
                    UpdatePhase::Done
                }
                _ => return Err(ServiceError::InvalidState),
            };
            return Ok(self.state);
        }

        if !success {
            match self.phase {
                UpdatePhase::Drain | UpdatePhase::Stop => {
                    self.state = UpdateState::Failed;
                    self.phase = UpdatePhase::Done;
                }
                UpdatePhase::Replace => {
                    self.state = UpdateState::RollingBack;
                    self.phase = UpdatePhase::RollbackReplace;
                }
                UpdatePhase::Start | UpdatePhase::Verify | UpdatePhase::Commit => {
                    self.state = UpdateState::RollingBack;
                    self.phase = UpdatePhase::RollbackStop;
                }
                _ => return Err(ServiceError::InvalidState),
            }
            return Ok(self.state);
        }

        self.state = UpdateState::InProgress;
        self.phase = match self.phase {
            UpdatePhase::Drain => UpdatePhase::Stop,
            UpdatePhase::Stop => UpdatePhase::Replace,
            UpdatePhase::Replace => UpdatePhase::Start,
            UpdatePhase::Start => UpdatePhase::Verify,
            UpdatePhase::Verify => UpdatePhase::Commit,
            UpdatePhase::Commit => {
                self.state = UpdateState::Committed;
                UpdatePhase::Done
            }
            _ => return Err(ServiceError::InvalidState),
        };
        Ok(self.state)
    }
}

/// One ordered status entry for startup or Settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StatusEntry {
    pub id: ServiceId,
    pub class: ServiceClass,
    pub state: LifecycleState,
    pub health: HealthState,
    pub ready: bool,
    pub restarts: u8,
}

impl StatusEntry {
    /// Builds a status entry from a lifecycle record.
    pub const fn from_runtime(class: ServiceClass, runtime: &ServiceRuntime) -> Self {
        Self {
            id: runtime.id(),
            class,
            state: runtime.state(),
            health: runtime.health(),
            ready: runtime.is_ready(),
            restarts: runtime.restarts(),
        }
    }

    /// Returns true when this entry is healthy and serving.
    pub const fn is_serving(&self) -> bool {
        matches!(self.state, LifecycleState::Ready)
            && self.ready
            && matches!(self.health, HealthState::Healthy)
    }
}

/// Bounded deterministic status summary.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StatusSummary {
    entries: [Option<StatusEntry>; MAX_SERVICES],
    len: u8,
}

impl StatusSummary {
    /// Creates an empty summary.
    pub const fn new() -> Self {
        Self {
            entries: [None; MAX_SERVICES],
            len: 0,
        }
    }

    /// Appends one entry in registration order.
    pub fn push(&mut self, entry: StatusEntry) -> Result<(), ServiceError> {
        if self.entries[..self.len as usize]
            .iter()
            .flatten()
            .any(|existing| existing.id == entry.id)
        {
            return Err(ServiceError::DuplicateService);
        }
        let len = self.len as usize;
        if len >= MAX_SERVICES {
            return Err(ServiceError::Capacity);
        }
        self.entries[len] = Some(entry);
        self.len += 1;
        Ok(())
    }

    pub const fn len(&self) -> usize {
        self.len as usize
    }

    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterates over entries in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = &StatusEntry> + '_ {
        self.entries[..self.len as usize]
            .iter()
            .filter_map(|entry| entry.as_ref())
    }

    /// Returns true when every critical entry is ready and healthy.
    pub fn critical_ready(&self) -> bool {
        let mut count = 0usize;
        for entry in self.iter() {
            if entry.class == ServiceClass::BuiltinCritical {
                count += 1;
                if !entry.is_serving() {
                    return false;
                }
            }
        }
        count > 0
    }

    /// Counts failed entries.
    pub fn failed_count(&self) -> usize {
        self.iter()
            .filter(|entry| entry.state == LifecycleState::Failed)
            .count()
    }

    /// Renders deterministic lines:
    /// `id=state,health,ready=yes|no,restarts=N\n`.
    pub fn render_text(&self, out: &mut [u8]) -> Result<usize, ServiceError> {
        let mut cursor = 0usize;
        for entry in self.iter() {
            append(out, &mut cursor, entry.id.as_str().as_bytes())?;
            append(out, &mut cursor, b"=")?;
            append(out, &mut cursor, entry.state.as_str().as_bytes())?;
            append(out, &mut cursor, b",")?;
            append(out, &mut cursor, entry.health.as_str().as_bytes())?;
            append(
                out,
                &mut cursor,
                if entry.ready {
                    b",ready=yes"
                } else {
                    b",ready=no"
                },
            )?;
            append(out, &mut cursor, b",restarts=")?;
            append_number(out, &mut cursor, u64::from(entry.restarts))?;
            append(out, &mut cursor, b"\n")?;
        }
        Ok(cursor)
    }
}

impl Default for StatusSummary {
    fn default() -> Self {
        Self::new()
    }
}

fn append(out: &mut [u8], cursor: &mut usize, bytes: &[u8]) -> Result<(), ServiceError> {
    let end = cursor
        .checked_add(bytes.len())
        .ok_or(ServiceError::BufferTooSmall)?;
    if end > out.len() {
        return Err(ServiceError::BufferTooSmall);
    }
    out[*cursor..end].copy_from_slice(bytes);
    *cursor = end;
    Ok(())
}

fn append_number(out: &mut [u8], cursor: &mut usize, mut value: u64) -> Result<(), ServiceError> {
    let mut digits = [0u8; 20];
    let mut index = digits.len();
    if value == 0 {
        index -= 1;
        digits[index] = b'0';
    } else {
        while value > 0 && index > 0 {
            index -= 1;
            digits[index] = b'0' + (value % 10) as u8;
            value /= 10;
        }
    }
    append(out, cursor, &digits[index..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{InstanceMode, ServiceId, ServiceOrigin, trigger};
    use crate::runtime::ServiceRuntime;

    fn id(text: &str) -> ServiceId {
        ServiceId::parse(text).unwrap()
    }

    fn definition(
        class: ServiceClass,
        origin: ServiceOrigin,
        autostart: bool,
    ) -> ServiceDefinition {
        let mut item =
            ServiceDefinition::new(id("org.nova.example"), Version::new(1, 0, 0), class, origin);
        item.autostart = autostart;
        if class == ServiceClass::BuiltinCritical {
            item.triggers = trigger::BOOT;
        } else if class == ServiceClass::UserSession {
            item.triggers = trigger::USER_SESSION;
            item.instance = InstanceMode::PerUserSession;
        } else {
            item.triggers = trigger::ON_DEMAND;
            if autostart {
                item.triggers |= trigger::BOOT;
            }
        }
        item
    }

    #[test]
    fn admin_control_matrix() {
        let critical = definition(ServiceClass::BuiltinCritical, ServiceOrigin::Builtin, true);
        let optional = definition(
            ServiceClass::OptionalSystem,
            ServiceOrigin::SignedOfficial,
            true,
        );
        let session = definition(
            ServiceClass::UserSession,
            ServiceOrigin::SignedOfficial,
            false,
        );

        assert_eq!(
            authorize_control(
                AdminRole::StandardUser,
                ControlScope::System,
                AdminControl::Start,
                &optional,
                false
            ),
            Err(ServiceError::PermissionDenied)
        );
        assert_eq!(
            authorize_control(
                AdminRole::StandardUser,
                ControlScope::OwnSession,
                AdminControl::Stop,
                &session,
                false
            ),
            Ok(())
        );
        assert_eq!(
            authorize_control(
                AdminRole::StandardUser,
                ControlScope::OwnSession,
                AdminControl::Remove,
                &session,
                false
            ),
            Err(ServiceError::PermissionDenied)
        );
        assert_eq!(
            authorize_control(
                AdminRole::Administrator,
                ControlScope::System,
                AdminControl::Stop,
                &critical,
                false
            ),
            Err(ServiceError::RiskConfirmationRequired)
        );
        assert_eq!(
            authorize_control(
                AdminRole::Administrator,
                ControlScope::System,
                AdminControl::Stop,
                &critical,
                true
            ),
            Ok(())
        );
        assert_eq!(
            authorize_control(
                AdminRole::Administrator,
                ControlScope::System,
                AdminControl::DisableAutostart,
                &critical,
                true
            ),
            Err(ServiceError::ProtectedService)
        );
        assert_eq!(
            authorize_control(
                AdminRole::Administrator,
                ControlScope::System,
                AdminControl::Remove,
                &critical,
                true
            ),
            Err(ServiceError::ProtectedService)
        );
        assert_eq!(
            authorize_control(
                AdminRole::Administrator,
                ControlScope::System,
                AdminControl::Start,
                &optional,
                false
            ),
            Ok(())
        );
        assert_eq!(
            authorize_control(
                AdminRole::Administrator,
                ControlScope::System,
                AdminControl::DisableAutostart,
                &optional,
                true
            ),
            Ok(())
        );
        assert_eq!(
            authorize_control(
                AdminRole::Administrator,
                ControlScope::OwnSession,
                AdminControl::Stop,
                &optional,
                false
            ),
            Err(ServiceError::PermissionDenied)
        );
    }

    #[test]
    fn quotas_report_each_limit() {
        let limits = ServiceLimits::default_optional();
        assert_eq!(validate_limits(&limits), Ok(()));
        let mut usage = ServiceUsage::default();
        assert_eq!(check_limits(&limits, &usage), Ok(()));
        usage.memory_bytes = limits.max_memory_bytes + 1;
        assert_eq!(check_limits(&limits, &usage), Err(QuotaError::Memory));
        usage = ServiceUsage::default();
        usage.handles = limits.max_handles + 1;
        assert_eq!(check_limits(&limits, &usage), Err(QuotaError::Handles));
        usage = ServiceUsage::default();
        usage.ipc_payload_bytes = limits.max_ipc_payload_bytes + 1;
        assert_eq!(check_limits(&limits, &usage), Err(QuotaError::IpcPayload));
        usage = ServiceUsage::default();
        usage.children = limits.max_children + 1;
        assert_eq!(check_limits(&limits, &usage), Err(QuotaError::Children));
        usage = ServiceUsage::default();
        usage.diagnostics_bytes = limits.max_diagnostics_bytes + 1;
        assert_eq!(check_limits(&limits, &usage), Err(QuotaError::Diagnostics));
        usage = ServiceUsage::default();
        usage.cpu_percent = limits.cpu_percent + 1;
        assert_eq!(check_limits(&limits, &usage), Err(QuotaError::Cpu));
        let broken = ServiceLimits {
            cpu_percent: 0,
            ..limits
        };
        assert_eq!(
            check_limits(&broken, &ServiceUsage::default()),
            Err(QuotaError::InvalidLimits)
        );
        assert_eq!(validate_limits(&broken), Err(ServiceError::InvalidInput));
    }

    #[test]
    fn autostart_rules() {
        let none = AutostartPolicy::default();
        let consented = AutostartPolicy {
            user_consent: true,
            background_role_declared: true,
        };
        let critical = definition(ServiceClass::BuiltinCritical, ServiceOrigin::Builtin, true);
        let official = definition(
            ServiceClass::OptionalSystem,
            ServiceOrigin::SignedOfficial,
            true,
        );
        let third_party = definition(
            ServiceClass::OptionalSystem,
            ServiceOrigin::ThirdParty,
            true,
        );
        let session_auto = definition(
            ServiceClass::UserSession,
            ServiceOrigin::SignedOfficial,
            true,
        );
        assert!(wants_autostart(&critical));
        assert_eq!(can_autostart(&critical, &none), Ok(()));
        assert_eq!(can_autostart(&official, &none), Ok(()));
        assert_eq!(
            can_autostart(&third_party, &none),
            Err(ServiceError::PermissionDenied)
        );
        assert_eq!(can_autostart(&third_party, &consented), Ok(()));
        assert_eq!(
            can_autostart(&session_auto, &none),
            Err(ServiceError::PermissionDenied)
        );
        assert_eq!(can_autostart(&session_auto, &consented), Ok(()));
        let not_auto = definition(
            ServiceClass::OptionalSystem,
            ServiceOrigin::ThirdParty,
            false,
        );
        assert_eq!(can_autostart(&not_auto, &none), Ok(()));
    }

    fn plan() -> UpdatePlan {
        UpdatePlan::new(
            id("org.nova.network"),
            Version::new(1, 0, 0),
            Version::new(1, 1, 0),
            Version::new(1, 0, 0),
            4096,
            true,
            true,
        )
        .unwrap()
    }

    #[test]
    fn update_plan_rejects_unverified_and_missing_rollback() {
        let id = id("org.nova.network");
        assert_eq!(
            UpdatePlan::new(
                id,
                Version::new(1, 0, 0),
                Version::new(1, 1, 0),
                Version::new(1, 0, 0),
                4096,
                false,
                true
            ),
            Err(ServiceError::UnverifiedPackage)
        );
        assert_eq!(
            UpdatePlan::new(
                id,
                Version::new(1, 0, 0),
                Version::new(1, 1, 0),
                Version::new(1, 0, 0),
                4096,
                true,
                false
            ),
            Err(ServiceError::RollbackUnavailable)
        );
        assert_eq!(
            UpdatePlan::new(
                id,
                Version::new(1, 0, 0),
                Version::new(1, 1, 0),
                Version::new(1, 1, 0),
                4096,
                true,
                true
            ),
            Err(ServiceError::RollbackUnavailable)
        );
        assert_eq!(
            UpdatePlan::new(
                id,
                Version::new(1, 0, 0),
                Version::new(1, 1, 0),
                Version::new(1, 0, 0),
                0,
                true,
                true
            ),
            Err(ServiceError::InvalidInput)
        );
    }

    #[test]
    fn update_plan_success_and_rollback_paths() {
        let mut good = plan();
        for expected_phase in [
            UpdatePhase::Stop,
            UpdatePhase::Replace,
            UpdatePhase::Start,
            UpdatePhase::Verify,
            UpdatePhase::Commit,
        ] {
            assert_eq!(good.advance(true), Ok(UpdateState::InProgress));
            assert_eq!(good.phase(), expected_phase);
        }
        assert_eq!(good.advance(true), Ok(UpdateState::Committed));
        assert_eq!(good.phase(), UpdatePhase::Done);
        assert!(good.is_terminal());
        assert_eq!(good.advance(true), Err(ServiceError::InvalidState));

        let mut early_failure = plan();
        assert_eq!(early_failure.advance(false), Ok(UpdateState::Failed));
        assert_eq!(early_failure.phase(), UpdatePhase::Done);

        let mut replace_failure = plan();
        replace_failure.advance(true).unwrap();
        replace_failure.advance(true).unwrap();
        assert_eq!(replace_failure.phase(), UpdatePhase::Replace);
        assert_eq!(replace_failure.advance(false), Ok(UpdateState::RollingBack));
        assert_eq!(replace_failure.phase(), UpdatePhase::RollbackReplace);
        assert_eq!(replace_failure.advance(true), Ok(UpdateState::RollingBack));
        assert_eq!(replace_failure.phase(), UpdatePhase::RollbackStart);
        assert_eq!(replace_failure.advance(true), Ok(UpdateState::RolledBack));
        assert_eq!(replace_failure.phase(), UpdatePhase::Done);

        let mut verify_failure = plan();
        for _ in 0..4 {
            verify_failure.advance(true).unwrap();
        }
        assert_eq!(verify_failure.phase(), UpdatePhase::Verify);
        assert_eq!(verify_failure.advance(false), Ok(UpdateState::RollingBack));
        assert_eq!(verify_failure.phase(), UpdatePhase::RollbackStop);
        assert_eq!(verify_failure.advance(true), Ok(UpdateState::RollingBack));
        assert_eq!(verify_failure.phase(), UpdatePhase::RollbackReplace);
        assert_eq!(verify_failure.advance(true), Ok(UpdateState::RollingBack));
        assert_eq!(verify_failure.phase(), UpdatePhase::RollbackStart);
        assert_eq!(verify_failure.advance(true), Ok(UpdateState::RolledBack));

        let mut rollback_failed = plan();
        rollback_failed.advance(true).unwrap();
        rollback_failed.advance(true).unwrap();
        rollback_failed.advance(true).unwrap();
        rollback_failed.advance(false).unwrap();
        assert_eq!(rollback_failed.state(), UpdateState::RollingBack);
        assert_eq!(rollback_failed.advance(false), Ok(UpdateState::Failed));
        assert!(rollback_failed.is_terminal());
    }

    #[test]
    fn status_summary_is_deterministic_and_bounded() {
        let critical_id = id("org.nova.storage");
        let mut storage = ServiceRuntime::new(critical_id);
        storage.begin_start(0).unwrap();
        storage.mark_ready(10).unwrap();
        let optional_id = id("org.nova.audio");
        let mut audio = ServiceRuntime::new(optional_id);
        audio.begin_start(0).unwrap();
        audio
            .fail_start_attempt(10, crate::runtime::FailureReason::StartFailed)
            .unwrap();
        audio
            .fail_start_attempt(20, crate::runtime::FailureReason::StartFailed)
            .unwrap();
        audio.tick(1_020).unwrap();
        audio
            .fail_start_attempt(1_030, crate::runtime::FailureReason::StartFailed)
            .unwrap();
        audio
            .fail_start_attempt(1_040, crate::runtime::FailureReason::StartFailed)
            .unwrap();
        audio.tick(3_040).unwrap();
        audio
            .fail_start_attempt(3_050, crate::runtime::FailureReason::StartFailed)
            .unwrap();
        audio
            .fail_start_attempt(3_060, crate::runtime::FailureReason::StartFailed)
            .unwrap();
        audio.tick(7_060).unwrap();
        audio
            .fail_start_attempt(7_070, crate::runtime::FailureReason::StartFailed)
            .unwrap();
        audio
            .fail_start_attempt(7_080, crate::runtime::FailureReason::StartFailed)
            .unwrap();
        assert_eq!(audio.state(), LifecycleState::Failed);

        let mut summary = StatusSummary::new();
        assert!(!summary.critical_ready());
        summary
            .push(StatusEntry::from_runtime(
                ServiceClass::BuiltinCritical,
                &storage,
            ))
            .unwrap();
        summary
            .push(StatusEntry::from_runtime(
                ServiceClass::OptionalSystem,
                &audio,
            ))
            .unwrap();
        assert_eq!(
            summary.push(StatusEntry::from_runtime(
                ServiceClass::OptionalSystem,
                &audio
            )),
            Err(ServiceError::DuplicateService)
        );
        assert!(summary.critical_ready());
        assert_eq!(summary.failed_count(), 1);
        assert_eq!(summary.len(), 2);
        let mut buffer = [0u8; 256];
        let written = summary.render_text(&mut buffer).unwrap();
        let text = core::str::from_utf8(&buffer[..written]).unwrap();
        assert_eq!(
            text,
            "org.nova.storage=ready,healthy,ready=yes,restarts=0\norg.nova.audio=failed,unhealthy,ready=no,restarts=3\n"
        );
        let mut tiny = [0u8; 10];
        assert_eq!(
            summary.render_text(&mut tiny),
            Err(ServiceError::BufferTooSmall)
        );
    }
}
