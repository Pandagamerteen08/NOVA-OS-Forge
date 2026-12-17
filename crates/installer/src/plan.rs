//! Installation stage state machine, progress, cancellation and repair policy.

use crate::InstallError;

/// Ordered installation stages.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InstallStage {
    Preflight,
    Confirm,
    Partition,
    Format,
    StageSystem,
    InstallBootloader,
    Verify,
    Complete,
}

impl InstallStage {
    /// Stages in execution order.
    pub const ALL: [InstallStage; 8] = [
        Self::Preflight,
        Self::Confirm,
        Self::Partition,
        Self::Format,
        Self::StageSystem,
        Self::InstallBootloader,
        Self::Verify,
        Self::Complete,
    ];

    /// Index in `ALL`.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Stage label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Preflight => "Preflight checks",
            Self::Confirm => "Review and confirm",
            Self::Partition => "Write partition table",
            Self::Format => "Create filesystems",
            Self::StageSystem => "Stage system files",
            Self::InstallBootloader => "Install bootloader",
            Self::Verify => "Verify installation",
            Self::Complete => "Complete",
        }
    }

    /// True for stages that modify the target disk.
    pub const fn writes_to_disk(self) -> bool {
        matches!(
            self,
            Self::Partition | Self::Format | Self::StageSystem | Self::InstallBootloader
        )
    }

    const fn next(self) -> Option<InstallStage> {
        match self {
            Self::Preflight => Some(Self::Confirm),
            Self::Confirm => Some(Self::Partition),
            Self::Partition => Some(Self::Format),
            Self::Format => Some(Self::StageSystem),
            Self::StageSystem => Some(Self::InstallBootloader),
            Self::InstallBootloader => Some(Self::Verify),
            Self::Verify => Some(Self::Complete),
            Self::Complete => None,
        }
    }
}

/// State of one installation stage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StageState {
    Pending,
    Running,
    Done,
    Failed,
}

/// Result of finishing one stage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OperationOutcome {
    Completed,
    Failed,
}

/// Measured progress for a running stage. Percentages are returned only when
/// the stage has a real total; indeterminate stages never fabricate a value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StageProgress {
    pub stage: InstallStage,
    pub units_done: u64,
    pub units_total: u64,
    pub indeterminate: bool,
}

impl StageProgress {
    /// Creates measured or indeterminate progress.
    pub fn new(
        stage: InstallStage,
        units_done: u64,
        units_total: u64,
        indeterminate: bool,
    ) -> Result<Self, InstallError> {
        if !indeterminate && (units_total == 0 || units_done > units_total) {
            return Err(InstallError::InvalidArgument);
        }
        Ok(Self {
            stage,
            units_done,
            units_total,
            indeterminate,
        })
    }

    /// Returns progress in basis points (0..=10000), or None when no real total
    /// exists.
    pub fn percent_bps(&self) -> Option<u32> {
        if self.indeterminate || self.units_total == 0 {
            return None;
        }
        let done = u128::from(self.units_done);
        let total = u128::from(self.units_total);
        Some(((done * 10_000) / total) as u32)
    }
}

/// Cancellation result with an honest statement of disk state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CancelOutcome {
    /// Canceled before any target write; no disk changes.
    AllowedNoChanges,
    /// Canceled between completed stages after writes; completed work remains
    /// and is reported truthfully.
    AllowedAtSafePoint,
    /// A write stage is active; cancellation is unsafe.
    DeniedUnsafe,
}

/// Actions enabled only after complete verification.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CompletionActions {
    pub restart_now: bool,
    pub power_off: bool,
}

/// Verification items that must all pass before completion actions open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerificationChecks {
    pub hashes: bool,
    pub manifest: bool,
    pub filesystem: bool,
    pub boot_files: bool,
}

impl VerificationChecks {
    /// True when every required verification item passed.
    pub const fn all_passed(&self) -> bool {
        self.hashes && self.manifest && self.filesystem && self.boot_files
    }
}

/// Post-failure report. NOVA never pretends that written changes were rolled
/// back automatically.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FailureReport {
    pub failed_stage: InstallStage,
    pub completed_mask: u8,
    pub writes_committed: bool,
    pub can_retry: bool,
    pub can_recover: bool,
    pub false_rollback_claimed: bool,
}

impl FailureReport {
    /// Number of completed stages before the failure.
    pub fn completed_stages(&self) -> u8 {
        self.completed_mask.count_ones() as u8
    }
}

/// Bounded installer session state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InstallSession {
    states: [StageState; 8],
    current: InstallStage,
    confirmed: bool,
    committed: bool,
    canceled: bool,
    verification: Option<VerificationChecks>,
    failed_stage: Option<InstallStage>,
}

impl Default for InstallSession {
    fn default() -> Self {
        Self::new()
    }
}

impl InstallSession {
    /// Fresh session. Preflight has not run yet.
    pub fn new() -> Self {
        Self {
            states: [StageState::Pending; 8],
            current: InstallStage::Preflight,
            confirmed: false,
            committed: false,
            canceled: false,
            verification: None,
            failed_stage: None,
        }
    }

    /// Current stage.
    pub const fn current_stage(&self) -> InstallStage {
        self.current
    }

    /// State of a stage.
    pub fn state(&self, stage: InstallStage) -> StageState {
        self.states[stage.index()]
    }

    /// True after the write phase has begun.
    pub const fn writes_committed(&self) -> bool {
        self.committed
    }

    /// True when cancellation was accepted.
    pub const fn is_canceled(&self) -> bool {
        self.canceled
    }

    /// True when destructive confirmation matched.
    pub const fn is_confirmed(&self) -> bool {
        self.confirmed
    }

    /// Successful verification checks, if verification completed.
    pub const fn verification(&self) -> Option<VerificationChecks> {
        self.verification
    }

    /// Marks the Preflight stage as running.
    pub fn begin_preflight(&mut self) -> Result<(), InstallError> {
        if self.current != InstallStage::Preflight || self.states[0] != StageState::Pending {
            return Err(InstallError::InvalidState);
        }
        self.states[0] = StageState::Running;
        Ok(())
    }

    /// Finishes preflight and moves to review/confirmation.
    pub fn complete_preflight(&mut self) -> Result<(), InstallError> {
        if self.current != InstallStage::Preflight {
            return Err(InstallError::InvalidState);
        }
        if self.states[0] == StageState::Pending {
            self.states[0] = StageState::Running;
        }
        if self.states[0] != StageState::Running {
            return Err(InstallError::InvalidState);
        }
        self.states[0] = StageState::Done;
        self.current = InstallStage::Confirm;
        Ok(())
    }

    /// Confirms the destructive operation. The phrase must exactly match a
    /// non-empty expected phrase.
    pub fn confirm_destructive(
        &mut self,
        typed_phrase: &str,
        expected_phrase: &str,
    ) -> Result<(), InstallError> {
        if self.current != InstallStage::Confirm || self.canceled {
            return Err(InstallError::InvalidState);
        }
        if expected_phrase.is_empty() || typed_phrase != expected_phrase {
            return Err(InstallError::ConfirmationMismatch);
        }
        self.states[InstallStage::Confirm.index()] = StageState::Done;
        self.current = InstallStage::Partition;
        self.confirmed = true;
        Ok(())
    }

    /// Begins the first write stage. This is the commit point: before it no
    /// target changes exist; after it completion actions require verification.
    pub fn begin_write(&mut self) -> Result<(), InstallError> {
        if !self.confirmed || self.committed || self.canceled || self.failed_stage.is_some() {
            return Err(InstallError::InvalidState);
        }
        if self.current != InstallStage::Partition
            || self.states[InstallStage::Partition.index()] != StageState::Pending
        {
            return Err(InstallError::InvalidState);
        }
        self.committed = true;
        self.states[InstallStage::Partition.index()] = StageState::Running;
        Ok(())
    }

    /// Begins the current pending non-Partition write or verify stage.
    pub fn begin_stage(&mut self) -> Result<(), InstallError> {
        if !self.committed || self.canceled || self.failed_stage.is_some() {
            return Err(InstallError::InvalidState);
        }
        let index = self.current.index();
        if self.current == InstallStage::Complete
            || self.current == InstallStage::Partition
            || self.states[index] != StageState::Pending
        {
            return Err(InstallError::InvalidState);
        }
        self.states[index] = StageState::Running;
        Ok(())
    }

    /// Finishes a running write stage and advances to the next stage.
    pub fn finish_stage(
        &mut self,
        stage: InstallStage,
        outcome: OperationOutcome,
    ) -> Result<(), InstallError> {
        if self.current != stage || !stage.writes_to_disk() {
            return Err(InstallError::InvalidState);
        }
        let index = stage.index();
        if self.states[index] != StageState::Running {
            return Err(InstallError::InvalidState);
        }
        match outcome {
            OperationOutcome::Completed => {
                self.states[index] = StageState::Done;
                self.current = stage.next().ok_or(InstallError::InvalidState)?;
                Ok(())
            }
            OperationOutcome::Failed => {
                self.states[index] = StageState::Failed;
                self.failed_stage = Some(stage);
                Err(InstallError::InvalidState)
            }
        }
    }

    /// Runs verification. All checks must pass to open completion actions.
    pub fn verify(&mut self, checks: VerificationChecks) -> Result<(), InstallError> {
        if self.current != InstallStage::Verify
            || self.states[InstallStage::Verify.index()] != StageState::Running
            || self.canceled
            || self.failed_stage.is_some()
        {
            return Err(InstallError::InvalidState);
        }
        if !checks.all_passed() {
            self.states[InstallStage::Verify.index()] = StageState::Failed;
            self.failed_stage = Some(InstallStage::Verify);
            return Err(InstallError::VerificationRequired);
        }
        self.states[InstallStage::Verify.index()] = StageState::Done;
        self.verification = Some(checks);
        self.current = InstallStage::Complete;
        self.states[InstallStage::Complete.index()] = StageState::Done;
        Ok(())
    }

    /// Completion choices are available only after all stages and verification
    /// passed.
    pub fn completion_actions(&self) -> Result<CompletionActions, InstallError> {
        if self.current != InstallStage::Complete
            || self.canceled
            || self.failed_stage.is_some()
            || self.verification.map(|v| v.all_passed()) != Some(true)
            || self.states[InstallStage::Complete.index()] != StageState::Done
        {
            return Err(InstallError::VerificationRequired);
        }
        Ok(CompletionActions {
            restart_now: true,
            power_off: true,
        })
    }

    /// Attempts cancellation. Before the write commit, no changes exist. After
    /// commit, cancellation is allowed only at a stage boundary; an active
    /// write stage is denied.
    pub fn cancel(&mut self) -> Result<CancelOutcome, InstallError> {
        if self.canceled || self.current == InstallStage::Complete || self.failed_stage.is_some() {
            return Err(InstallError::InvalidState);
        }
        if !self.committed {
            self.canceled = true;
            return Ok(CancelOutcome::AllowedNoChanges);
        }
        let index = self.current.index();
        if self.states[index] == StageState::Running {
            return Ok(CancelOutcome::DeniedUnsafe);
        }
        self.canceled = true;
        Ok(CancelOutcome::AllowedAtSafePoint)
    }

    /// Produces a truthful failure report for the current failed stage.
    pub fn failure_report(&self) -> Result<FailureReport, InstallError> {
        let failed = self.failed_stage.ok_or(InstallError::InvalidState)?;
        let mut completed_mask = 0u8;
        for stage in InstallStage::ALL {
            if self.states[stage.index()] == StageState::Done {
                completed_mask |= 1u8 << stage.index();
            }
        }
        Ok(FailureReport {
            failed_stage: failed,
            completed_mask,
            writes_committed: self.committed,
            can_retry: true,
            can_recover: true,
            false_rollback_claimed: false,
        })
    }

    /// Retries a failed stage from its beginning. A failed Verify stage can be
    /// retried, while write stages remain recorded as committed.
    pub fn retry_failed(&mut self) -> Result<(), InstallError> {
        let failed = self.failed_stage.ok_or(InstallError::InvalidState)?;
        if failed == InstallStage::Verify {
            self.states[failed.index()] = StageState::Pending;
            self.failed_stage = None;
            self.current = InstallStage::Verify;
            return Ok(());
        }
        if !failed.writes_to_disk() || !self.committed {
            return Err(InstallError::InvalidState);
        }
        self.states[failed.index()] = StageState::Pending;
        self.failed_stage = None;
        self.current = failed;
        // Partition retries run directly because the Partition stage was
        // already begun and committed as one step.
        if failed == InstallStage::Partition {
            self.states[failed.index()] = StageState::Running;
        }
        Ok(())
    }

    /// Records failure of the currently running write stage.
    pub fn fail_current_stage(&mut self) -> Result<(), InstallError> {
        let stage = self.current;
        if !stage.writes_to_disk() || self.states[stage.index()] != StageState::Running {
            return Err(InstallError::InvalidState);
        }
        self.states[stage.index()] = StageState::Failed;
        self.failed_stage = Some(stage);
        Ok(())
    }
}

/// Repair/reinstall policy for an existing NOVA installation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReinstallPolicy {
    /// Repair system files and boot files; keep data.
    Repair,
    /// Reinstall system files; keep user data unless erased explicitly.
    ReinstallPreserveData,
    /// Reinstall and erase user data after explicit confirmation.
    ReinstallEraseData,
}

impl ReinstallPolicy {
    /// True when existing user data must be preserved.
    pub const fn preserves_user_data(self) -> bool {
        !matches!(self, Self::ReinstallEraseData)
    }

    /// True when a separate explicit erase confirmation is required.
    pub const fn requires_erase_confirmation(self) -> bool {
        matches!(self, Self::ReinstallEraseData)
    }

    /// True when removal guidance must be shown; there is no in-OS uninstaller.
    pub const fn removal_guidance_required(self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed_checks() -> VerificationChecks {
        VerificationChecks {
            hashes: true,
            manifest: true,
            filesystem: true,
            boot_files: true,
        }
    }

    fn to_verify_ready() -> InstallSession {
        let mut session = to_bootloader_done();
        session.begin_stage().unwrap();
        session
    }

    fn to_bootloader_done() -> InstallSession {
        let mut session = InstallSession::new();
        session.begin_preflight().unwrap();
        session.complete_preflight().unwrap();
        session
            .confirm_destructive("ERASE DISK", "ERASE DISK")
            .unwrap();
        session.begin_write().unwrap();
        for stage in [
            InstallStage::Partition,
            InstallStage::Format,
            InstallStage::StageSystem,
            InstallStage::InstallBootloader,
        ] {
            if stage != InstallStage::Partition {
                session.begin_stage().unwrap();
            }
            session
                .finish_stage(stage, OperationOutcome::Completed)
                .unwrap();
        }
        session
    }

    #[test]
    fn full_install_requires_verification_before_completion_actions() {
        let mut session = to_verify_ready();
        assert_eq!(
            session.completion_actions(),
            Err(InstallError::VerificationRequired)
        );
        session.verify(passed_checks()).unwrap();
        assert_eq!(
            session.completion_actions().unwrap(),
            CompletionActions {
                restart_now: true,
                power_off: true
            }
        );
        assert_eq!(session.current_stage(), InstallStage::Complete);
    }

    #[test]
    fn confirmation_phrase_must_match_exactly() {
        let mut session = InstallSession::new();
        session.begin_preflight().unwrap();
        session.complete_preflight().unwrap();
        assert_eq!(
            session.confirm_destructive("erase disk", "ERASE DISK"),
            Err(InstallError::ConfirmationMismatch)
        );
        assert_eq!(
            session.confirm_destructive("", ""),
            Err(InstallError::ConfirmationMismatch)
        );
        assert!(!session.writes_committed());
        session
            .confirm_destructive("ERASE DISK", "ERASE DISK")
            .unwrap();
        assert!(session.is_confirmed());
        assert!(!session.writes_committed());
    }

    #[test]
    fn cancel_before_commit_makes_no_changes() {
        let mut session = InstallSession::new();
        session.begin_preflight().unwrap();
        session.complete_preflight().unwrap();
        assert_eq!(session.cancel(), Ok(CancelOutcome::AllowedNoChanges));
        assert!(!session.writes_committed());
        assert!(session.is_canceled());
        assert_eq!(session.cancel(), Err(InstallError::InvalidState));
    }

    #[test]
    fn cancel_during_write_is_denied_and_at_safe_point_is_honest() {
        let mut session = to_bootloader_done();
        // Verify is pending: a stage boundary after writes.
        assert_eq!(session.cancel(), Ok(CancelOutcome::AllowedAtSafePoint));
        assert!(session.writes_committed());

        let mut running = InstallSession::new();
        running.begin_preflight().unwrap();
        running.complete_preflight().unwrap();
        running
            .confirm_destructive("ERASE DISK", "ERASE DISK")
            .unwrap();
        running.begin_write().unwrap();
        // Partition is actively writing. Cancelling now is denied.
        assert_eq!(running.cancel(), Ok(CancelOutcome::DeniedUnsafe));
        assert!(!running.is_canceled());
    }

    #[test]
    fn failure_reports_completed_work_and_allows_retry() {
        let mut session = to_verify_ready();
        assert_eq!(
            session.verify(VerificationChecks {
                hashes: true,
                manifest: false,
                filesystem: true,
                boot_files: true,
            }),
            Err(InstallError::VerificationRequired)
        );
        let report = session.failure_report().unwrap();
        assert_eq!(report.failed_stage, InstallStage::Verify);
        assert_eq!(report.completed_stages(), 6);
        assert!(report.writes_committed);
        assert!(!report.false_rollback_claimed);
        assert_eq!(
            session.completion_actions(),
            Err(InstallError::VerificationRequired)
        );
        session.retry_failed().unwrap();
        session.begin_stage().unwrap();
        session.verify(passed_checks()).unwrap();
        assert!(session.completion_actions().is_ok());
    }

    #[test]
    fn write_stage_failure_can_retry_without_false_rollback() {
        let mut session = InstallSession::new();
        session.begin_preflight().unwrap();
        session.complete_preflight().unwrap();
        session.confirm_destructive("ERASE", "ERASE").unwrap();
        session.begin_write().unwrap();
        session
            .finish_stage(InstallStage::Partition, OperationOutcome::Failed)
            .unwrap_err();
        let report = session.failure_report().unwrap();
        assert_eq!(report.failed_stage, InstallStage::Partition);
        assert!(report.can_retry && report.can_recover);
        assert_eq!(report.completed_stages(), 2);
        session.retry_failed().unwrap();
        assert_eq!(session.state(InstallStage::Partition), StageState::Running);
        session
            .finish_stage(InstallStage::Partition, OperationOutcome::Completed)
            .unwrap();
        assert_eq!(session.current_stage(), InstallStage::Format);
    }

    #[test]
    fn progress_never_fabricates_percentages() {
        let measured = StageProgress::new(InstallStage::StageSystem, 25, 100, false).unwrap();
        assert_eq!(measured.percent_bps(), Some(2500));
        let indeterminate = StageProgress::new(InstallStage::Verify, 0, 0, true).unwrap();
        assert_eq!(indeterminate.percent_bps(), None);
        assert_eq!(
            StageProgress::new(InstallStage::Verify, 1, 0, false),
            Err(InstallError::InvalidArgument)
        );
        assert_eq!(
            StageProgress::new(InstallStage::Verify, 2, 1, false),
            Err(InstallError::InvalidArgument)
        );
    }

    #[test]
    fn repair_and_reinstall_policies_preserve_user_data_as_approved() {
        assert!(ReinstallPolicy::Repair.preserves_user_data());
        assert!(ReinstallPolicy::ReinstallPreserveData.preserves_user_data());
        assert!(!ReinstallPolicy::ReinstallEraseData.preserves_user_data());
        assert!(ReinstallPolicy::ReinstallEraseData.requires_erase_confirmation());
        assert!(ReinstallPolicy::Repair.removal_guidance_required());
    }
}
