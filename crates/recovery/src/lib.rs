//! Native NOVA recovery policy core.
//!
//! This crate is `no_std`, allocation-free and has no unsafe. It models the
//! offline recovery environment: startup inspection findings, safe repair
//! proposals with explicit confirmation, previous-slot restore, filesystem
//! verify/repair evidence, encryption unlock requests, offline backup/restore,
//! factory-reset warnings and settings snapshots. It performs no filesystem,
//! cryptographic, bootloader or hardware writes; those are done by the trusted
//! recovery service after the confirmed plan is accepted.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate std;

pub mod disk;

/// Maximum findings in one startup inspection.
pub const MAX_FINDINGS: usize = 16;
/// Maximum repairs in one plan.
pub const MAX_REPAIR_ACTIONS: usize = 8;
/// Maximum label bytes in an unlock request.
pub const MAX_LABEL_BYTES: usize = 64;
/// Typed confirmation phrase for high-risk repairs.
pub const REPAIR_CONFIRMATION_PHRASE: &str = "REPAIR NOVA";
/// Typed confirmation phrase for restoring the previous system slot.
pub const SLOT_RESTORE_CONFIRMATION_PHRASE: &str = "RESTORE NOVA SLOT";
/// Typed confirmation phrase for factory reset.
pub const FACTORY_RESET_CONFIRMATION_PHRASE: &str = "RESET NOVA";

/// System slot identifier.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SystemSlot {
    /// Slot A.
    A,
    /// Slot B.
    B,
}

impl SystemSlot {
    /// Short ASCII label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }
}

/// Recovery error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryError {
    /// Fixed-capacity collection is full.
    Capacity,
    /// Output buffer is too small.
    BufferTooSmall,
    /// Explicit confirmation was not supplied.
    ConfirmationRequired,
    /// Typed phrase did not match.
    TypedPhraseMismatch,
    /// The supplied system slot is the active one.
    SlotAlreadyActive,
    /// The supplied slot failed health verification.
    SlotNotHealthy,
    /// No prior slot is available.
    NoPreviousSlot,
    /// The finding/inspection has nothing safe to repair.
    NothingToRepair,
    /// Evidence flags contradict each other.
    InconsistentEvidence,
    /// Label or identifier is invalid.
    InvalidIdentifier,
    /// Network is forbidden in the offline recovery environment.
    NetworkForbidden,
    /// User session is forbidden in recovery.
    UserSessionForbidden,
    /// Backup archive checksum has not been verified.
    ArchiveNotVerified,
    /// Overwrite confirmation is required for restore.
    OverwriteNotConfirmed,
    /// Unencrypted-media warning was not acknowledged.
    UnencryptedWarningRequired,
    /// Destroying encryption keys was not requested.
    KeyDestructionRequired,
    /// Destroying user data was not requested.
    UserDataDestructionNotRequested,
    /// A settings snapshot must exist and be valid before this action.
    SnapshotRequired,
    /// Snapshot sequence space is exhausted or trigger is wrong.
    SnapshotMismatch,
    /// Selected removal guidance lacks required recovery details.
    RemovalGuidanceIncomplete,
}

/// Area checked during startup inspection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckArea {
    /// UEFI system partition.
    Esp,
    /// Limine/kernel boot files.
    BootFiles,
    /// UEFI boot entries.
    UefiEntries,
    /// Active A/B system slot.
    ActiveSlot,
    /// System manifest.
    SystemManifest,
    /// File/payload hashes.
    Hashes,
    /// Native filesystem consistency.
    Filesystem,
    /// Critical services.
    CriticalServices,
}

/// Finding severity.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Severity {
    /// Informational only.
    Info,
    /// Non-critical problem.
    Warning,
    /// Boot or data-integrity blocking problem.
    Critical,
}

/// Proposed repair action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepairAction {
    /// Rewrite the NOVA UEFI boot entry.
    RewriteBootEntry,
    /// Restore missing or corrupt boot files.
    RestoreBootFiles,
    /// Select a different active system slot.
    SetActiveSlot(SystemSlot),
    /// Rewrite a corrupt system manifest from verified metadata.
    RewriteSystemManifest,
    /// Run verified filesystem repair.
    RepairFilesystem,
    /// Re-enable a required critical service.
    EnableCriticalServices,
}

/// Risk level for one planned repair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepairRisk {
    /// Safe repair preserves user data.
    Safe,
    /// Higher-risk repair requires the typed phrase.
    HighRisk,
}

/// One startup inspection finding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Finding {
    /// Checked area.
    pub area: CheckArea,
    /// Stable machine-readable code.
    pub code: &'static str,
    /// Severity.
    pub severity: Severity,
    /// Whether the finding can be repaired.
    pub repairable: bool,
    /// Safe repair action when available.
    pub safe_repair: Option<RepairAction>,
    /// Short human-readable reason key.
    pub detail_key: &'static str,
}

/// Bounded startup inspection result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StartupInspection {
    findings: [Option<Finding>; MAX_FINDINGS],
    len: usize,
}

impl Default for StartupInspection {
    fn default() -> Self {
        Self::new()
    }
}

impl StartupInspection {
    /// Empty inspection.
    pub const fn new() -> Self {
        Self {
            findings: [None; MAX_FINDINGS],
            len: 0,
        }
    }

    /// Add one finding.
    pub fn push(&mut self, finding: Finding) -> Result<(), RecoveryError> {
        if self.len >= MAX_FINDINGS {
            return Err(RecoveryError::Capacity);
        }
        self.findings[self.len] = Some(finding);
        self.len += 1;
        Ok(())
    }

    /// Number of findings.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// True when no finding was recorded.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterate findings in insertion order.
    pub fn findings(&self) -> impl Iterator<Item = &Finding> {
        self.findings[..self.len].iter().filter_map(Option::as_ref)
    }

    /// Count findings with critical severity.
    pub fn critical_count(&self) -> usize {
        self.findings()
            .filter(|finding| finding.severity == Severity::Critical)
            .count()
    }

    /// True when any warning or critical finding needs attention.
    pub fn needs_attention(&self) -> bool {
        self.findings()
            .any(|finding| finding.severity != Severity::Info)
    }

    /// Collect unique safe repairs proposed by repairable findings.
    pub fn propose_safe_repairs(
        &self,
        output: &mut [RepairPlanItem],
    ) -> Result<usize, RecoveryError> {
        let mut count = 0usize;
        for finding in self.findings() {
            if !finding.repairable {
                continue;
            }
            let Some(action) = finding.safe_repair else {
                continue;
            };
            let already = output[..count].iter().any(|item| item.action == action);
            if already {
                continue;
            }
            if count >= output.len() {
                return Err(RecoveryError::BufferTooSmall);
            }
            output[count] = RepairPlanItem {
                action,
                risk: RepairRisk::Safe,
                requires_typed_phrase: false,
            };
            count += 1;
        }
        Ok(count)
    }
}

fn valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_LABEL_BYTES
        && label.is_ascii()
        && !label.bytes().any(|byte| byte.is_ascii_control())
}

/// One planned repair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepairPlanItem {
    /// Action to apply.
    pub action: RepairAction,
    /// Risk classification.
    pub risk: RepairRisk,
    /// Whether the typed phrase is required in addition to confirmation.
    pub requires_typed_phrase: bool,
}

/// Explicit user confirmation for a repair.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepairConfirmation<'a> {
    /// Explicit confirmation flag.
    pub explicit_confirmation: bool,
    /// Typed phrase, checked only when required.
    pub typed_phrase: &'a str,
}

/// Bounded repair plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepairPlan {
    items: [Option<RepairPlanItem>; MAX_REPAIR_ACTIONS],
    len: usize,
}

impl RepairPlan {
    /// Empty plan.
    pub const fn new() -> Self {
        Self {
            items: [None; MAX_REPAIR_ACTIONS],
            len: 0,
        }
    }

    /// Create a plan from safe proposals.
    pub fn from_safe_proposals(proposals: &[RepairPlanItem]) -> Result<Self, RecoveryError> {
        let mut plan = Self::new();
        for item in proposals {
            plan.push(*item)?;
        }
        Ok(plan)
    }

    /// Add one planned action.
    pub fn push(&mut self, item: RepairPlanItem) -> Result<(), RecoveryError> {
        if self.len >= MAX_REPAIR_ACTIONS {
            return Err(RecoveryError::Capacity);
        }
        self.items[self.len] = Some(item);
        self.len += 1;
        Ok(())
    }

    /// Number of actions.
    pub const fn len(&self) -> usize {
        self.len
    }

    /// True when empty.
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether any action requires the typed phrase.
    pub fn requires_typed_phrase(&self) -> bool {
        self.items()
            .any(|item| item.requires_typed_phrase || item.risk == RepairRisk::HighRisk)
    }

    /// Iterate planned actions.
    pub fn items(&self) -> impl Iterator<Item = &RepairPlanItem> {
        self.items[..self.len].iter().filter_map(Option::as_ref)
    }

    /// Check confirmation without applying the plan.
    pub fn check_confirmation(
        &self,
        confirmation: RepairConfirmation<'_>,
    ) -> Result<(), RecoveryError> {
        if self.is_empty() {
            return Ok(());
        }
        if !confirmation.explicit_confirmation {
            return Err(RecoveryError::ConfirmationRequired);
        }
        if self.requires_typed_phrase() && confirmation.typed_phrase != REPAIR_CONFIRMATION_PHRASE {
            return Err(RecoveryError::TypedPhraseMismatch);
        }
        Ok(())
    }

    /// Apply the plan after confirmation. User data is always preserved.
    pub fn apply(
        &self,
        confirmation: RepairConfirmation<'_>,
    ) -> Result<RepairOutcome, RecoveryError> {
        self.check_confirmation(confirmation)?;
        let mut outcome = RepairOutcome::new();
        for item in self.items() {
            outcome.push(item.action)?;
        }
        Ok(outcome)
    }
}

impl Default for RepairPlan {
    fn default() -> Self {
        Self::new()
    }
}

/// Result of applying repairs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RepairOutcome {
    applied: [Option<RepairAction>; MAX_REPAIR_ACTIONS],
    len: usize,
    /// Repairs never touch user files.
    pub data_preserved: bool,
    /// Whether the boot path should restart after repairs.
    pub requires_reboot: bool,
}

impl RepairOutcome {
    /// Empty outcome.
    pub const fn new() -> Self {
        Self {
            applied: [None; MAX_REPAIR_ACTIONS],
            len: 0,
            data_preserved: true,
            requires_reboot: false,
        }
    }

    /// Add one applied action.
    pub fn push(&mut self, action: RepairAction) -> Result<(), RecoveryError> {
        if self.len >= MAX_REPAIR_ACTIONS {
            return Err(RecoveryError::Capacity);
        }
        self.applied[self.len] = Some(action);
        self.len += 1;
        self.requires_reboot = true;
        Ok(())
    }

    /// Number of applied actions.
    pub const fn applied_count(&self) -> usize {
        self.len
    }

    /// Iterate applied actions.
    pub fn actions(&self) -> impl Iterator<Item = &RepairAction> {
        self.applied[..self.len].iter().filter_map(Option::as_ref)
    }
}

impl Default for RepairOutcome {
    fn default() -> Self {
        Self::new()
    }
}

/// Plan to restore the previous system slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotRestorePlan {
    /// Currently active slot.
    pub current_active: SystemSlot,
    /// Previous known-good slot to activate.
    pub previous_slot: SystemSlot,
}

/// Outcome of previous-slot restore.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotRestoreOutcome {
    /// Newly active slot.
    pub active_slot: SystemSlot,
    /// Slot that failed and becomes the rollback target.
    pub failed_slot: SystemSlot,
    /// Only OS/system files move; user data is untouched.
    pub user_data_preserved: bool,
    /// Rollback scope is system-only.
    pub system_rollback_only: bool,
}

/// Plan restoring the previous system slot.
pub fn plan_previous_slot_restore(
    current_active: SystemSlot,
    previous_slot: SystemSlot,
    previous_slot_healthy: bool,
) -> Result<SlotRestorePlan, RecoveryError> {
    if current_active == previous_slot {
        return Err(RecoveryError::SlotAlreadyActive);
    }
    if !previous_slot_healthy {
        return Err(RecoveryError::SlotNotHealthy);
    }
    Ok(SlotRestorePlan {
        current_active,
        previous_slot,
    })
}

impl SlotRestorePlan {
    /// Apply the restore after explicit confirmation and typed phrase.
    pub fn apply(
        self,
        confirmation: RepairConfirmation<'_>,
    ) -> Result<SlotRestoreOutcome, RecoveryError> {
        if !confirmation.explicit_confirmation {
            return Err(RecoveryError::ConfirmationRequired);
        }
        if confirmation.typed_phrase != SLOT_RESTORE_CONFIRMATION_PHRASE {
            return Err(RecoveryError::TypedPhraseMismatch);
        }
        Ok(SlotRestoreOutcome {
            active_slot: self.previous_slot,
            failed_slot: self.current_active,
            user_data_preserved: true,
            system_rollback_only: true,
        })
    }
}

/// System rollback scope; user data is always excluded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RollbackScope {
    /// System files/slots are restored.
    pub system_components: bool,
    /// User data is restored only through a separate explicit backup restore.
    pub user_data: bool,
}

/// Approved system-only rollback scope.
pub const SYSTEM_ROLLBACK_SCOPE: RollbackScope = RollbackScope {
    system_components: true,
    user_data: false,
};

/// Validate that a rollback scope does not implicitly touch user data.
pub fn validate_rollback_scope(scope: RollbackScope) -> Result<(), RecoveryError> {
    if !scope.system_components || scope.user_data {
        return Err(RecoveryError::InconsistentEvidence);
    }
    Ok(())
}

/// Filesystem verify/repair evidence flags.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FsEvidence {
    /// A check actually ran.
    pub check_performed: bool,
    /// Check found consistent metadata.
    pub verified_consistent: bool,
    /// A repair was attempted.
    pub repair_attempted: bool,
    /// Repair was verified afterwards.
    pub repair_verified: bool,
    /// Mount was read-only during the check.
    pub read_only_mount: bool,
}

impl FsEvidence {
    /// Reject contradictory evidence claims.
    pub fn validate(&self) -> Result<(), RecoveryError> {
        if self.verified_consistent && !self.check_performed {
            return Err(RecoveryError::InconsistentEvidence);
        }
        if self.repair_attempted && !self.check_performed {
            return Err(RecoveryError::InconsistentEvidence);
        }
        if self.repair_verified && !self.repair_attempted {
            return Err(RecoveryError::InconsistentEvidence);
        }
        Ok(())
    }

    /// True when the filesystem is known consistent.
    pub const fn is_clean(&self) -> bool {
        self.check_performed && self.verified_consistent && !self.repair_attempted
    }
}

/// Encryption unlock method.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnlockMethod {
    /// Local recovery key.
    RecoveryKey,
    /// Local passphrase.
    LocalPassphrase,
}

/// Encryption unlock request. It contains no key or passphrase material.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnlockRequest<'a> {
    /// Nonzero volume identifier.
    pub volume_id: u32,
    /// Volume label.
    pub label: &'a str,
    /// Requested unlock method.
    pub method: UnlockMethod,
}

impl<'a> UnlockRequest<'a> {
    /// Build and validate a request.
    pub fn new(
        volume_id: u32,
        label: &'a str,
        method: UnlockMethod,
    ) -> Result<Self, RecoveryError> {
        if volume_id == 0 || !valid_label(label) {
            return Err(RecoveryError::InvalidIdentifier);
        }
        Ok(Self {
            volume_id,
            label,
            method,
        })
    }
}

/// Reason unlock failed (supplied by the crypto/volume layer).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnlockFailure {
    /// Key/passphrase was wrong.
    WrongCredential,
    /// Volume header or key slot is corrupt.
    CorruptHeader,
    /// Device disappeared or cannot be read.
    DeviceUnavailable,
}

/// Unlock result report. Never stores key material in logs.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnlockReport<'a> {
    /// Requested unlock volume/method.
    pub request: UnlockRequest<'a>,
    /// Whether unlock succeeded.
    pub unlocked: bool,
    /// Failure reason when not unlocked.
    pub failure: Option<UnlockFailure>,
    /// Reports never include key/passphrase material.
    pub key_material_logged: bool,
    /// Recovery unlock never uses the network.
    pub network_used: bool,
}

impl<'a> UnlockReport<'a> {
    /// Build a consistent unlock report.
    pub fn new(
        request: UnlockRequest<'a>,
        unlocked: bool,
        failure: Option<UnlockFailure>,
    ) -> Result<Self, RecoveryError> {
        if unlocked && failure.is_some() {
            return Err(RecoveryError::InconsistentEvidence);
        }
        if !unlocked && failure.is_none() {
            return Err(RecoveryError::InconsistentEvidence);
        }
        Ok(Self {
            request,
            unlocked,
            failure,
            key_material_logged: false,
            network_used: false,
        })
    }
}

/// Offline backup/restore operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OfflineDataOperation {
    /// Export archive to removable media.
    Backup,
    /// Restore archive from removable media.
    Restore,
}

/// Offline backup/restore request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OfflineDataRequest {
    /// Operation kind.
    pub operation: OfflineDataOperation,
    /// Nonzero removable-media identifier.
    pub media_id: u32,
    /// Archive checksum verified.
    pub archive_checksum_verified: bool,
    /// Restore overwrite confirmation acknowledged.
    pub overwrite_confirmed: bool,
    /// Network access is never permitted.
    pub network_required: bool,
}

impl OfflineDataRequest {
    /// Validate request rules; restore validates before overwriting.
    pub fn validate(&self) -> Result<(), RecoveryError> {
        if self.media_id == 0 {
            return Err(RecoveryError::InvalidIdentifier);
        }
        if self.network_required {
            return Err(RecoveryError::NetworkForbidden);
        }
        if !self.archive_checksum_verified {
            return Err(RecoveryError::ArchiveNotVerified);
        }
        if self.operation == OfflineDataOperation::Restore && !self.overwrite_confirmed {
            return Err(RecoveryError::OverwriteNotConfirmed);
        }
        Ok(())
    }
}

/// Offline recovery environment policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RecoveryEnvironment {
    /// User session is not available in recovery.
    pub user_session_allowed: bool,
    /// Background network is not available in recovery.
    pub background_network_allowed: bool,
    /// Local diagnostics/export remain available offline.
    pub local_diagnostics_allowed: bool,
}

/// Approved offline recovery environment policy.
pub const OFFLINE_RECOVERY_ENVIRONMENT: RecoveryEnvironment = RecoveryEnvironment {
    user_session_allowed: false,
    background_network_allowed: false,
    local_diagnostics_allowed: true,
};

impl RecoveryEnvironment {
    /// Validate offline-only recovery rules.
    pub fn validate(&self) -> Result<(), RecoveryError> {
        if self.user_session_allowed {
            return Err(RecoveryError::UserSessionForbidden);
        }
        if self.background_network_allowed {
            return Err(RecoveryError::NetworkForbidden);
        }
        Ok(())
    }
}

/// Factory reset request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FactoryResetRequest<'a> {
    /// Number of encrypted volumes whose keys must be destroyed.
    pub encrypted_volume_count: u8,
    /// Unencrypted user data exists and cannot be securely erased.
    pub unencrypted_user_data_present: bool,
    /// Key destruction was explicitly requested.
    pub key_destruction_requested: bool,
    /// User-data destruction was explicitly requested.
    pub user_data_destruction_requested: bool,
    /// Explicit reset confirmation.
    pub explicit_confirmation: bool,
    /// Typed reset phrase.
    pub typed_phrase: &'a str,
    /// Unencrypted-media warning was acknowledged.
    pub unencrypted_warning_acknowledged: bool,
}

/// Validated factory reset plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FactoryResetPlan {
    /// Destroy encryption keys on encrypted volumes.
    pub destroy_keys: bool,
    /// Destroy user data.
    pub destroy_user_data: bool,
    /// Unencrypted data may remain after reset.
    pub unencrypted_data_may_remain: bool,
    /// Warning was shown and acknowledged.
    pub unencrypted_warning_shown: bool,
    /// Reset is offline-only.
    pub network_used: bool,
}

/// Outcome of an applied factory reset plan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FactoryResetOutcome {
    /// Keys destroyed.
    pub keys_destroyed: bool,
    /// User data destruction requested/executed.
    pub user_data_destroyed: bool,
    /// Unencrypted media may still contain old bytes.
    pub unencrypted_data_may_remain: bool,
    /// Network was not used.
    pub network_used: bool,
}

/// Validate and plan a factory reset, including all confirmation gates.
pub fn plan_factory_reset(
    request: FactoryResetRequest<'_>,
) -> Result<FactoryResetPlan, RecoveryError> {
    if !request.explicit_confirmation || request.typed_phrase != FACTORY_RESET_CONFIRMATION_PHRASE {
        return Err(RecoveryError::ConfirmationRequired);
    }
    if request.encrypted_volume_count > 0 && !request.key_destruction_requested {
        return Err(RecoveryError::KeyDestructionRequired);
    }
    if !request.user_data_destruction_requested {
        return Err(RecoveryError::UserDataDestructionNotRequested);
    }
    if request.unencrypted_user_data_present && !request.unencrypted_warning_acknowledged {
        return Err(RecoveryError::UnencryptedWarningRequired);
    }
    Ok(FactoryResetPlan {
        destroy_keys: request.encrypted_volume_count > 0 && request.key_destruction_requested,
        destroy_user_data: true,
        unencrypted_data_may_remain: request.unencrypted_user_data_present,
        unencrypted_warning_shown: request.unencrypted_user_data_present
            && request.unencrypted_warning_acknowledged,
        network_used: false,
    })
}

impl FactoryResetPlan {
    /// Apply the confirmed plan. It never uses the network.
    pub fn apply(self) -> FactoryResetOutcome {
        FactoryResetOutcome {
            keys_destroyed: self.destroy_keys,
            user_data_destroyed: self.destroy_user_data,
            unencrypted_data_may_remain: self.unencrypted_data_may_remain,
            network_used: false,
        }
    }
}

/// Reason a settings snapshot is required.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotTrigger {
    /// Before a settings/OS schema migration.
    Migration,
    /// Before resetting settings.
    Reset,
    /// Before changing recovery configuration.
    RecoveryChange,
    /// Before rolling back the system.
    SystemRollback,
}

/// Versioned settings snapshot descriptor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    /// Monotonic sequence number.
    pub sequence: u32,
    /// What the snapshot protects.
    pub trigger: SnapshotTrigger,
    /// Settings schema version captured.
    pub settings_version: u32,
    /// Snapshot contents were validated.
    pub valid: bool,
}

/// Bounded settings snapshot log.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnapshotLog {
    latest: Option<Snapshot>,
    next_sequence: u32,
}

impl SnapshotLog {
    /// Empty log starting at sequence 1.
    pub const fn new() -> Self {
        Self {
            latest: None,
            next_sequence: 1,
        }
    }

    /// Record a validated snapshot before an action.
    ///
    /// Callers must set `snapshot_created` and `snapshot_valid` only after the
    /// snapshot writer/checker reports success. Missing or invalid snapshots
    /// block the protected action.
    pub fn record(
        &mut self,
        trigger: SnapshotTrigger,
        settings_version: u32,
        snapshot_created: bool,
        snapshot_valid: bool,
    ) -> Result<Snapshot, RecoveryError> {
        if !snapshot_created || !snapshot_valid {
            return Err(RecoveryError::SnapshotRequired);
        }
        let snapshot = Snapshot {
            sequence: self.next_sequence,
            trigger,
            settings_version,
            valid: true,
        };
        self.next_sequence = self
            .next_sequence
            .checked_add(1)
            .ok_or(RecoveryError::Capacity)?;
        self.latest = Some(snapshot);
        Ok(snapshot)
    }

    /// Latest snapshot.
    pub const fn latest(&self) -> Option<Snapshot> {
        self.latest
    }

    /// Ensure a valid snapshot exists for `trigger` before the action proceeds.
    pub fn verify_before_action(
        &self,
        trigger: SnapshotTrigger,
    ) -> Result<Snapshot, RecoveryError> {
        match self.latest {
            Some(snapshot) if snapshot.valid && snapshot.trigger == trigger => Ok(snapshot),
            _ => Err(RecoveryError::SnapshotRequired),
        }
    }
}

impl Default for SnapshotLog {
    fn default() -> Self {
        Self::new()
    }
}

/// Removal guidance that must be present for NOVA removal documentation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RemovalGuidance {
    /// Stable documentation key.
    pub document_key: &'static str,
    /// User must export data before removal.
    pub requires_data_export: bool,
    /// Recovery/alternate media is available offline.
    pub offline_only: bool,
    /// Guidance covers firmware boot entries and partitions.
    pub covers_boot_entries_and_partitions: bool,
    /// Network is not required.
    pub network_required: bool,
}

impl RemovalGuidance {
    /// Validate that removal guidance is complete and offline.
    pub fn validate(&self) -> Result<(), RecoveryError> {
        if self.document_key.is_empty()
            || !self.requires_data_export
            || !self.offline_only
            || !self.covers_boot_entries_and_partitions
            || self.network_required
        {
            return Err(RecoveryError::RemovalGuidanceIncomplete);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warning_finding() -> Finding {
        Finding {
            area: CheckArea::BootFiles,
            code: "boot.missing_loader",
            severity: Severity::Critical,
            repairable: true,
            safe_repair: Some(RepairAction::RestoreBootFiles),
            detail_key: "recovery.boot.loader_missing",
        }
    }

    #[test]
    fn inspection_proposes_unique_safe_repairs_and_tracks_severity() {
        let mut inspection = StartupInspection::new();
        assert!(inspection.is_empty());
        assert!(!inspection.needs_attention());
        inspection.push(warning_finding()).unwrap();
        inspection
            .push(Finding {
                area: CheckArea::UefiEntries,
                code: "boot.entry_missing",
                severity: Severity::Warning,
                repairable: true,
                safe_repair: Some(RepairAction::RewriteBootEntry),
                detail_key: "recovery.boot.entry_missing",
            })
            .unwrap();
        inspection.push(warning_finding()).unwrap();
        inspection
            .push(Finding {
                area: CheckArea::Hashes,
                code: "manifest.bad",
                severity: Severity::Critical,
                repairable: true,
                safe_repair: Some(RepairAction::RestoreBootFiles),
                detail_key: "recovery.manifest.bad",
            })
            .unwrap();
        inspection
            .push(Finding {
                area: CheckArea::Filesystem,
                code: "fs.corrupt",
                severity: Severity::Critical,
                repairable: false,
                safe_repair: None,
                detail_key: "recovery.fs.corrupt",
            })
            .unwrap();
        assert_eq!(inspection.len(), 5);
        assert_eq!(inspection.critical_count(), 4);
        assert!(inspection.needs_attention());

        let mut output = [RepairPlanItem {
            action: RepairAction::RestoreBootFiles,
            risk: RepairRisk::Safe,
            requires_typed_phrase: false,
        }; 8];
        let count = inspection.propose_safe_repairs(&mut output).unwrap();
        assert_eq!(count, 2);
        assert_eq!(output[0].action, RepairAction::RestoreBootFiles);
        assert_eq!(output[1].action, RepairAction::RewriteBootEntry);

        let mut tiny = [RepairPlanItem {
            action: RepairAction::RewriteBootEntry,
            risk: RepairRisk::Safe,
            requires_typed_phrase: false,
        }; 1];
        assert_eq!(
            inspection.propose_safe_repairs(&mut tiny),
            Err(RecoveryError::BufferTooSmall)
        );
    }

    #[test]
    fn inspection_capacity_is_bounded() {
        let mut inspection = StartupInspection::new();
        for _ in 0..MAX_FINDINGS {
            inspection.push(warning_finding()).unwrap();
        }
        assert_eq!(
            inspection.push(warning_finding()),
            Err(RecoveryError::Capacity)
        );
    }

    #[test]
    fn repair_plan_requires_explicit_confirmation() {
        let item = RepairPlanItem {
            action: RepairAction::RestoreBootFiles,
            risk: RepairRisk::Safe,
            requires_typed_phrase: false,
        };
        let plan = RepairPlan::from_safe_proposals(&[item]).unwrap();
        assert_eq!(plan.len(), 1);
        assert_eq!(
            plan.check_confirmation(RepairConfirmation {
                explicit_confirmation: false,
                typed_phrase: "",
            }),
            Err(RecoveryError::ConfirmationRequired)
        );
        let outcome = plan
            .apply(RepairConfirmation {
                explicit_confirmation: true,
                typed_phrase: "",
            })
            .unwrap();
        assert_eq!(outcome.applied_count(), 1);
        assert!(outcome.data_preserved);
        assert!(outcome.requires_reboot);
        assert_eq!(
            outcome.actions().next(),
            Some(&RepairAction::RestoreBootFiles)
        );
    }

    #[test]
    fn high_risk_repair_requires_typed_phrase_and_empty_plan_is_safe() {
        let mut plan = RepairPlan::new();
        plan.push(RepairPlanItem {
            action: RepairAction::SetActiveSlot(SystemSlot::B),
            risk: RepairRisk::HighRisk,
            requires_typed_phrase: true,
        })
        .unwrap();
        assert!(plan.requires_typed_phrase());
        assert_eq!(
            plan.apply(RepairConfirmation {
                explicit_confirmation: true,
                typed_phrase: "wrong",
            }),
            Err(RecoveryError::TypedPhraseMismatch)
        );
        let outcome = plan
            .apply(RepairConfirmation {
                explicit_confirmation: true,
                typed_phrase: REPAIR_CONFIRMATION_PHRASE,
            })
            .unwrap();
        assert_eq!(outcome.applied_count(), 1);
        assert!(outcome.data_preserved);

        let empty = RepairPlan::new();
        assert_eq!(
            empty
                .apply(RepairConfirmation {
                    explicit_confirmation: false,
                    typed_phrase: "",
                })
                .unwrap()
                .applied_count(),
            0
        );
    }

    #[test]
    fn previous_slot_restore_checks_health_and_confirmation() {
        assert_eq!(
            plan_previous_slot_restore(SystemSlot::A, SystemSlot::A, true),
            Err(RecoveryError::SlotAlreadyActive)
        );
        assert_eq!(
            plan_previous_slot_restore(SystemSlot::A, SystemSlot::B, false),
            Err(RecoveryError::SlotNotHealthy)
        );
        let plan = plan_previous_slot_restore(SystemSlot::A, SystemSlot::B, true).unwrap();
        assert_eq!(
            plan.apply(RepairConfirmation {
                explicit_confirmation: true,
                typed_phrase: "wrong",
            }),
            Err(RecoveryError::TypedPhraseMismatch)
        );
        let outcome = plan
            .apply(RepairConfirmation {
                explicit_confirmation: true,
                typed_phrase: SLOT_RESTORE_CONFIRMATION_PHRASE,
            })
            .unwrap();
        assert_eq!(outcome.active_slot, SystemSlot::B);
        assert_eq!(outcome.failed_slot, SystemSlot::A);
        assert!(outcome.user_data_preserved);
        assert!(outcome.system_rollback_only);
        assert_eq!(validate_rollback_scope(SYSTEM_ROLLBACK_SCOPE), Ok(()));
        assert_eq!(
            validate_rollback_scope(RollbackScope {
                system_components: true,
                user_data: true,
            }),
            Err(RecoveryError::InconsistentEvidence)
        );
    }

    #[test]
    fn filesystem_evidence_flags_are_consistent() {
        let clean = FsEvidence {
            check_performed: true,
            verified_consistent: true,
            repair_attempted: false,
            repair_verified: false,
            read_only_mount: true,
        };
        assert_eq!(clean.validate(), Ok(()));
        assert!(clean.is_clean());
        assert_eq!(
            FsEvidence {
                check_performed: false,
                verified_consistent: true,
                repair_attempted: false,
                repair_verified: false,
                read_only_mount: false,
            }
            .validate(),
            Err(RecoveryError::InconsistentEvidence)
        );
        assert_eq!(
            FsEvidence {
                check_performed: true,
                verified_consistent: false,
                repair_attempted: false,
                repair_verified: true,
                read_only_mount: false,
            }
            .validate(),
            Err(RecoveryError::InconsistentEvidence)
        );
        assert_eq!(
            FsEvidence {
                check_performed: false,
                verified_consistent: false,
                repair_attempted: true,
                repair_verified: false,
                read_only_mount: false,
            }
            .validate(),
            Err(RecoveryError::InconsistentEvidence)
        );
        let repaired = FsEvidence {
            check_performed: true,
            verified_consistent: false,
            repair_attempted: true,
            repair_verified: true,
            read_only_mount: false,
        };
        assert_eq!(repaired.validate(), Ok(()));
        assert!(!repaired.is_clean());
    }

    #[test]
    fn unlock_requests_validate_and_reports_never_log_secrets() {
        assert_eq!(
            UnlockRequest::new(0, "data", UnlockMethod::RecoveryKey),
            Err(RecoveryError::InvalidIdentifier)
        );
        assert_eq!(
            UnlockRequest::new(1, "", UnlockMethod::RecoveryKey),
            Err(RecoveryError::InvalidIdentifier)
        );
        assert_eq!(
            UnlockRequest::new(1, "bad\nlabel", UnlockMethod::RecoveryKey),
            Err(RecoveryError::InvalidIdentifier)
        );
        let request = UnlockRequest::new(7, "system", UnlockMethod::LocalPassphrase).unwrap();
        let report =
            UnlockReport::new(request, false, Some(UnlockFailure::WrongCredential)).unwrap();
        assert!(!report.unlocked);
        assert!(!report.key_material_logged);
        assert!(!report.network_used);
        assert_eq!(report.failure, Some(UnlockFailure::WrongCredential));
        assert_eq!(
            UnlockReport::new(request, true, Some(UnlockFailure::WrongCredential)),
            Err(RecoveryError::InconsistentEvidence)
        );
        assert_eq!(
            UnlockReport::new(request, false, None),
            Err(RecoveryError::InconsistentEvidence)
        );
    }

    #[test]
    fn offline_data_and_environment_policy_reject_network() {
        assert_eq!(OFFLINE_RECOVERY_ENVIRONMENT.validate(), Ok(()));
        assert_eq!(
            RecoveryEnvironment {
                user_session_allowed: true,
                ..OFFLINE_RECOVERY_ENVIRONMENT
            }
            .validate(),
            Err(RecoveryError::UserSessionForbidden)
        );
        assert_eq!(
            RecoveryEnvironment {
                background_network_allowed: true,
                ..OFFLINE_RECOVERY_ENVIRONMENT
            }
            .validate(),
            Err(RecoveryError::NetworkForbidden)
        );
        let backup = OfflineDataRequest {
            operation: OfflineDataOperation::Backup,
            media_id: 3,
            archive_checksum_verified: true,
            overwrite_confirmed: false,
            network_required: false,
        };
        assert_eq!(backup.validate(), Ok(()));
        assert_eq!(
            OfflineDataRequest {
                network_required: true,
                ..backup
            }
            .validate(),
            Err(RecoveryError::NetworkForbidden)
        );
        assert_eq!(
            OfflineDataRequest {
                archive_checksum_verified: false,
                ..backup
            }
            .validate(),
            Err(RecoveryError::ArchiveNotVerified)
        );
        let restore = OfflineDataRequest {
            operation: OfflineDataOperation::Restore,
            media_id: 3,
            archive_checksum_verified: true,
            overwrite_confirmed: true,
            network_required: false,
        };
        assert_eq!(restore.validate(), Ok(()));
        assert_eq!(
            OfflineDataRequest {
                overwrite_confirmed: false,
                ..restore
            }
            .validate(),
            Err(RecoveryError::OverwriteNotConfirmed)
        );
        assert_eq!(
            OfflineDataRequest {
                media_id: 0,
                ..backup
            }
            .validate(),
            Err(RecoveryError::InvalidIdentifier)
        );
    }

    #[test]
    fn factory_reset_requires_confirmation_key_destruction_and_unencrypted_warning() {
        let valid = FactoryResetRequest {
            encrypted_volume_count: 2,
            unencrypted_user_data_present: false,
            key_destruction_requested: true,
            user_data_destruction_requested: true,
            explicit_confirmation: true,
            typed_phrase: FACTORY_RESET_CONFIRMATION_PHRASE,
            unencrypted_warning_acknowledged: false,
        };
        let plan = plan_factory_reset(valid).unwrap();
        assert!(plan.destroy_keys);
        assert!(plan.destroy_user_data);
        assert!(!plan.unencrypted_data_may_remain);
        assert!(!plan.unencrypted_warning_shown);
        let outcome = plan.apply();
        assert!(outcome.keys_destroyed);
        assert!(outcome.user_data_destroyed);
        assert!(!outcome.unencrypted_data_may_remain);
        assert!(!outcome.network_used);

        assert_eq!(
            plan_factory_reset(FactoryResetRequest {
                explicit_confirmation: false,
                ..valid
            }),
            Err(RecoveryError::ConfirmationRequired)
        );
        assert_eq!(
            plan_factory_reset(FactoryResetRequest {
                typed_phrase: "RESET",
                ..valid
            }),
            Err(RecoveryError::ConfirmationRequired)
        );
        assert_eq!(
            plan_factory_reset(FactoryResetRequest {
                key_destruction_requested: false,
                ..valid
            }),
            Err(RecoveryError::KeyDestructionRequired)
        );
        assert_eq!(
            plan_factory_reset(FactoryResetRequest {
                user_data_destruction_requested: false,
                ..valid
            }),
            Err(RecoveryError::UserDataDestructionNotRequested)
        );
        let unencrypted = FactoryResetRequest {
            unencrypted_user_data_present: true,
            ..valid
        };
        assert_eq!(
            plan_factory_reset(unencrypted),
            Err(RecoveryError::UnencryptedWarningRequired)
        );
        let acknowledged = FactoryResetRequest {
            unencrypted_warning_acknowledged: true,
            ..unencrypted
        };
        let plan = plan_factory_reset(acknowledged).unwrap();
        assert!(plan.unencrypted_data_may_remain);
        assert!(plan.unencrypted_warning_shown);
        assert!(plan.apply().unencrypted_data_may_remain);
    }

    #[test]
    fn settings_snapshots_are_versioned_and_required_before_protected_actions() {
        let mut log = SnapshotLog::new();
        assert_eq!(log.latest(), None);
        assert_eq!(
            log.verify_before_action(SnapshotTrigger::Migration),
            Err(RecoveryError::SnapshotRequired)
        );
        assert_eq!(
            log.record(SnapshotTrigger::Migration, 4, false, false),
            Err(RecoveryError::SnapshotRequired)
        );
        assert_eq!(
            log.record(SnapshotTrigger::Migration, 4, true, false),
            Err(RecoveryError::SnapshotRequired)
        );
        let first = log
            .record(SnapshotTrigger::Migration, 4, true, true)
            .unwrap();
        assert_eq!(first.sequence, 1);
        assert_eq!(first.trigger, SnapshotTrigger::Migration);
        assert_eq!(
            log.verify_before_action(SnapshotTrigger::Migration),
            Ok(first)
        );
        assert_eq!(
            log.verify_before_action(SnapshotTrigger::Reset),
            Err(RecoveryError::SnapshotRequired)
        );
        let second = log.record(SnapshotTrigger::Reset, 4, true, true).unwrap();
        assert_eq!(second.sequence, 2);
        assert_eq!(log.verify_before_action(SnapshotTrigger::Reset), Ok(second));
        let third = log
            .record(SnapshotTrigger::RecoveryChange, 5, true, true)
            .unwrap();
        assert_eq!(third.sequence, 3);
        assert_eq!(third.settings_version, 5);
        let fourth = log
            .record(SnapshotTrigger::SystemRollback, 5, true, true)
            .unwrap();
        assert_eq!(fourth.sequence, 4);
        assert_eq!(
            log.verify_before_action(SnapshotTrigger::SystemRollback),
            Ok(fourth)
        );
    }

    #[test]
    fn removal_guidance_must_cover_export_boot_entries_and_offline_use() {
        let valid = RemovalGuidance {
            document_key: "recovery.removal",
            requires_data_export: true,
            offline_only: true,
            covers_boot_entries_and_partitions: true,
            network_required: false,
        };
        assert_eq!(valid.validate(), Ok(()));
        assert_eq!(
            RemovalGuidance {
                requires_data_export: false,
                ..valid
            }
            .validate(),
            Err(RecoveryError::RemovalGuidanceIncomplete)
        );
        assert_eq!(
            RemovalGuidance {
                network_required: true,
                ..valid
            }
            .validate(),
            Err(RecoveryError::RemovalGuidanceIncomplete)
        );
        assert_eq!(
            RemovalGuidance {
                covers_boot_entries_and_partitions: false,
                ..valid
            }
            .validate(),
            Err(RecoveryError::RemovalGuidanceIncomplete)
        );
    }

    #[test]
    fn bounded_plan_limits_are_enforced() {
        let mut plan = RepairPlan::new();
        for _ in 0..MAX_REPAIR_ACTIONS {
            plan.push(RepairPlanItem {
                action: RepairAction::RewriteBootEntry,
                risk: RepairRisk::Safe,
                requires_typed_phrase: false,
            })
            .unwrap();
        }
        assert_eq!(
            plan.push(RepairPlanItem {
                action: RepairAction::RewriteBootEntry,
                risk: RepairRisk::Safe,
                requires_typed_phrase: false,
            }),
            Err(RecoveryError::Capacity)
        );
        let mut outcome = RepairOutcome::new();
        for _ in 0..MAX_REPAIR_ACTIONS {
            outcome.push(RepairAction::RewriteBootEntry).unwrap();
        }
        assert_eq!(
            outcome.push(RepairAction::RewriteBootEntry),
            Err(RecoveryError::Capacity)
        );
    }
}
