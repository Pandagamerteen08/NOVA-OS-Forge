//! A/B update staging, activation and automatic rollback state machine.
//!
//! No download, install, staging or restart action is implicit. The caller
//! must supply explicit user approvals where required. Restart deferral keeps
//! the staged slot inactive. A staged slot gets one boot attempt; if the
//! system does not report healthy, the next boot decision rolls back to the
//! previous slot and records the failure, so a failed update cannot loop.

use crate::version::{Slot, UpdateError, VerifiedUpdate, Version};

/// Maximum number of boot attempts for a staged candidate before rollback.
pub const MAX_BOOT_ATTEMPTS: u8 = 1;
/// Maximum failures kept for summary (only the latest failure is stored).
pub const MAX_RECORDED_FAILURES: u16 = u16::MAX;

/// High-level update phase.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdatePhase {
    /// No update selected.
    Idle,
    /// Update offered and available for download.
    Available,
    /// Download is running visibly in the background.
    Downloading,
    /// Download completed and hash verified.
    Downloaded,
    /// Install approved; staging is writing the inactive slot.
    Staging,
    /// Candidate fully staged and verified, waiting for restart approval.
    Staged,
    /// User approved restart; next boot should attempt the candidate.
    PendingRestart,
    /// Candidate boot attempt is in progress.
    BootAttempting,
    /// Active slot runs a committed update.
    Healthy,
    /// Failed candidate rolled back to the previous slot.
    RolledBack,
    /// An unrecoverable failure was recorded.
    Failed,
}

/// Reason a candidate update failed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureReason {
    /// Staged slot did not reach a healthy state in its allowed attempt.
    ActivationFailed,
    /// Downloaded payload did not match the signed hash.
    HashMismatch,
    /// A required verification or approval step failed.
    VerificationFailed,
}

/// Latest recorded boot failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootFailure {
    /// Slot that failed.
    pub slot: Slot,
    /// Failure reason.
    pub reason: FailureReason,
}

/// Persistent boot marker for a candidate activation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BootRecord {
    /// Slot to attempt.
    pub candidate_slot: Slot,
    /// Known-good slot to return to.
    pub rollback_slot: Slot,
    /// Candidate version.
    pub candidate_version: Version,
    /// Number of attempts already started.
    pub attempts: u8,
}

/// Decision for the boot path / update coordinator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BootDecision {
    /// Attempt the candidate slot.
    AttemptSlot {
        /// Candidate slot.
        slot: Slot,
        /// Rollback slot.
        rollback_slot: Slot,
        /// Attempt number, starting at 1.
        attempt: u8,
    },
    /// Candidate failed; boot the previous known-good slot.
    RollbackToSlot {
        /// Slot to boot.
        slot: Slot,
        /// Failed candidate slot.
        failed_slot: Slot,
    },
}

/// Outcome of power-loss recovery for an unfinished download/staging attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryOutcome {
    /// No pending update existed.
    Clean,
    /// A partial download/staging write was discarded; active slot untouched.
    InterruptedWorkDiscarded,
    /// Candidate slot is attempted this boot.
    CandidateAttempt {
        /// Candidate slot.
        slot: Slot,
        /// Attempt number.
        attempt: u8,
    },
    /// Candidate exceeded its boot attempts and was rolled back.
    RolledBack {
        /// Restored active slot.
        active: Slot,
        /// Failed candidate slot.
        failed: Slot,
    },
}

/// Result of user-facing update presentation policy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RestartPrompt {
    /// No restart prompt is needed.
    None,
    /// Update is staged; restart needs explicit user approval.
    NeedsApproval,
    /// Restart was approved and is pending.
    ApprovedPending,
}

/// Notification shown if the user chooses shutdown while an update is staged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShutdownNotice {
    /// Stable localization key for the notice.
    pub message_key: &'static str,
    /// Notice never forces a restart.
    pub forces_restart: bool,
}

/// Bounded A/B update state machine.
#[derive(Clone, Debug)]
pub struct UpdateEngine<'a> {
    active_slot: Slot,
    installed_version: Version,
    phase: UpdatePhase,
    bundle: Option<VerifiedUpdate<'a>>,
    download_total: u64,
    download_done: u64,
    staging_done: u64,
    boot_record: Option<BootRecord>,
    failure_count: u16,
    last_failure: Option<BootFailure>,
}

impl<'a> UpdateEngine<'a> {
    /// Create an idle engine for the active slot and installed version.
    pub const fn new(active_slot: Slot, installed_version: Version) -> Self {
        Self {
            active_slot,
            installed_version,
            phase: UpdatePhase::Idle,
            bundle: None,
            download_total: 0,
            download_done: 0,
            staging_done: 0,
            boot_record: None,
            failure_count: 0,
            last_failure: None,
        }
    }

    /// Recover after a reboot or power loss from a persistent boot record.
    ///
    /// A record whose attempt count has already reached
    /// [`MAX_BOOT_ATTEMPTS`] rolls back immediately. Unfinished downloads and
    /// staging writes leave no record and are discarded; the active slot and
    /// user data stay untouched.
    pub fn recover(
        active_slot: Slot,
        installed_version: Version,
        record: Option<BootRecord>,
    ) -> (Self, RecoveryOutcome) {
        let mut engine = Self::new(active_slot, installed_version);
        let Some(record) = record else {
            engine.phase = UpdatePhase::Idle;
            return (engine, RecoveryOutcome::Clean);
        };

        if record.attempts >= MAX_BOOT_ATTEMPTS {
            engine.phase = UpdatePhase::RolledBack;
            engine.failure_count = engine.failure_count.saturating_add(1);
            engine.last_failure = Some(BootFailure {
                slot: record.candidate_slot,
                reason: FailureReason::ActivationFailed,
            });
            return (
                engine,
                RecoveryOutcome::RolledBack {
                    active: record.rollback_slot,
                    failed: record.candidate_slot,
                },
            );
        }

        let attempt = record.attempts.saturating_add(1);
        engine.phase = UpdatePhase::BootAttempting;
        engine.boot_record = Some(BootRecord {
            candidate_slot: record.candidate_slot,
            rollback_slot: record.rollback_slot,
            candidate_version: record.candidate_version,
            attempts: attempt,
        });
        (
            engine,
            RecoveryOutcome::CandidateAttempt {
                slot: record.candidate_slot,
                attempt,
            },
        )
    }

    /// Current state phase.
    pub const fn phase(&self) -> UpdatePhase {
        self.phase
    }

    /// Active system slot.
    pub const fn active_slot(&self) -> Slot {
        self.active_slot
    }

    /// Installed version on the active slot.
    pub const fn installed_version(&self) -> Version {
        self.installed_version
    }

    /// Verified update selected for this cycle.
    pub const fn bundle(&self) -> Option<&VerifiedUpdate<'a>> {
        self.bundle.as_ref()
    }

    /// Total download bytes for the current update.
    pub const fn download_total(&self) -> u64 {
        self.download_total
    }

    /// Bytes downloaded so far.
    pub const fn download_progress(&self) -> u64 {
        self.download_done
    }

    /// Staging bytes written so far.
    pub const fn staging_progress(&self) -> u64 {
        self.staging_done
    }

    /// Pending boot record, if a candidate activation exists.
    pub const fn boot_record(&self) -> Option<BootRecord> {
        self.boot_record
    }

    /// Recorded failure count.
    pub const fn failure_count(&self) -> u16 {
        self.failure_count
    }

    /// Latest recorded failure.
    pub const fn last_failure(&self) -> Option<BootFailure> {
        self.last_failure
    }

    /// Whether the download/install UI must remain visible in the background.
    pub const fn download_is_visible(&self) -> bool {
        matches!(
            self.phase,
            UpdatePhase::Downloading | UpdatePhase::Downloaded | UpdatePhase::Staging
        )
    }

    /// Restart prompt policy for the current phase.
    pub const fn restart_prompt(&self) -> RestartPrompt {
        match self.phase {
            UpdatePhase::Staged => RestartPrompt::NeedsApproval,
            UpdatePhase::PendingRestart => RestartPrompt::ApprovedPending,
            _ => RestartPrompt::None,
        }
    }

    /// Shutdown notice available for a staged update.
    ///
    /// The notice never forces a restart and is unavailable while staging is
    /// still writing or a download is in progress.
    pub const fn shutdown_notice(&self) -> Option<ShutdownNotice> {
        if matches!(self.phase, UpdatePhase::Staged) {
            Some(ShutdownNotice {
                message_key: "update.restart.ready",
                forces_restart: false,
            })
        } else {
            None
        }
    }

    /// Offer a verified update for download.
    pub fn offer(&mut self, update: VerifiedUpdate<'a>) -> Result<(), UpdateError> {
        if !matches!(
            self.phase,
            UpdatePhase::Idle
                | UpdatePhase::Available
                | UpdatePhase::Healthy
                | UpdatePhase::RolledBack
                | UpdatePhase::Failed
        ) {
            return Err(UpdateError::InvalidState);
        }
        self.bundle = Some(update);
        self.download_total = 0;
        self.download_done = 0;
        self.staging_done = 0;
        self.boot_record = None;
        self.phase = UpdatePhase::Available;
        Ok(())
    }

    /// Start a visible background download with an explicit total size.
    pub fn start_download(&mut self, total_bytes: u64) -> Result<(), UpdateError> {
        if self.phase != UpdatePhase::Available || self.bundle.is_none() {
            return Err(UpdateError::InvalidState);
        }
        if total_bytes == 0 {
            return Err(UpdateError::InvalidProgress);
        }
        self.download_total = total_bytes;
        self.download_done = 0;
        self.phase = UpdatePhase::Downloading;
        Ok(())
    }

    /// Record download progress; progress may not exceed the declared total.
    pub fn download_progress_update(&mut self, bytes_done: u64) -> Result<(), UpdateError> {
        if self.phase != UpdatePhase::Downloading {
            return Err(UpdateError::InvalidState);
        }
        if bytes_done > self.download_total || bytes_done < self.download_done {
            return Err(UpdateError::InvalidProgress);
        }
        self.download_done = bytes_done;
        Ok(())
    }

    /// Complete the download only after the full payload and hash are present.
    pub fn complete_download(&mut self, actual_sha256: [u8; 32]) -> Result<(), UpdateError> {
        if self.phase != UpdatePhase::Downloading {
            return Err(UpdateError::InvalidState);
        }
        let Some(bundle) = self.bundle else {
            return Err(UpdateError::NoPendingUpdate);
        };
        if self.download_done != self.download_total {
            return Err(UpdateError::InvalidProgress);
        }
        if actual_sha256 != bundle.sha256 {
            self.download_done = 0;
            self.phase = UpdatePhase::Available;
            self.last_failure = Some(BootFailure {
                slot: bundle.target_slot,
                reason: FailureReason::HashMismatch,
            });
            return Err(UpdateError::HashMismatch);
        }
        self.phase = UpdatePhase::Downloaded;
        Ok(())
    }

    /// Explicitly approve installing the downloaded update (staging begins).
    pub fn approve_install(&mut self, approved: bool) -> Result<(), UpdateError> {
        if self.phase != UpdatePhase::Downloaded {
            return Err(UpdateError::InvalidState);
        }
        if !approved {
            return Err(UpdateError::NotApproved);
        }
        let Some(bundle) = self.bundle else {
            return Err(UpdateError::NoPendingUpdate);
        };
        self.staging_done = 0;
        let required = bundle.required_space;
        if required == 0 {
            // A zero-byte candidate is valid only if nothing needs writing;
            // the engine still requires an explicit completion step.
        }
        self.phase = UpdatePhase::Staging;
        Ok(())
    }

    /// Record staging bytes; must not exceed the verified required size.
    pub fn staging_progress_update(&mut self, bytes_written: u64) -> Result<(), UpdateError> {
        if self.phase != UpdatePhase::Staging {
            return Err(UpdateError::InvalidState);
        }
        let Some(bundle) = self.bundle else {
            return Err(UpdateError::NoPendingUpdate);
        };
        if bytes_written > bundle.required_space || bytes_written < self.staging_done {
            return Err(UpdateError::InvalidProgress);
        }
        self.staging_done = bytes_written;
        Ok(())
    }

    /// Finish staging only after all bytes were written and verified.
    pub fn complete_staging(&mut self) -> Result<(), UpdateError> {
        if self.phase != UpdatePhase::Staging {
            return Err(UpdateError::InvalidState);
        }
        let Some(bundle) = self.bundle else {
            return Err(UpdateError::NoPendingUpdate);
        };
        if self.staging_done != bundle.required_space {
            return Err(UpdateError::InvalidProgress);
        }
        self.phase = UpdatePhase::Staged;
        Ok(())
    }

    /// Discard interrupted staging; the inactive slot is not activated.
    pub fn recover_interrupted_staging(&mut self) -> Result<RecoveryOutcome, UpdateError> {
        if !matches!(self.phase, UpdatePhase::Staging | UpdatePhase::Staged) {
            return Err(UpdateError::InvalidState);
        }
        self.staging_done = 0;
        self.phase = UpdatePhase::Downloaded;
        self.boot_record = None;
        Ok(RecoveryOutcome::InterruptedWorkDiscarded)
    }

    /// Cancel an un-staged or staged update without touching the active slot.
    pub fn discard_staged(&mut self) -> Result<(), UpdateError> {
        if !matches!(
            self.phase,
            UpdatePhase::Staged | UpdatePhase::Downloaded | UpdatePhase::Available
        ) {
            return Err(UpdateError::InvalidState);
        }
        self.bundle = None;
        self.download_total = 0;
        self.download_done = 0;
        self.staging_done = 0;
        self.boot_record = None;
        self.phase = UpdatePhase::Idle;
        Ok(())
    }

    /// Request restart to activate the staged slot.
    ///
    /// Restart is never implicit: `approved` must be true. Calling this with
    /// `false` leaves the staged update ready for later approval.
    pub fn request_restart(&mut self, approved: bool) -> Result<(), UpdateError> {
        if self.phase != UpdatePhase::Staged {
            return Err(UpdateError::InvalidState);
        }
        if !approved {
            return Err(UpdateError::RestartNotApproved);
        }
        let Some(bundle) = self.bundle else {
            return Err(UpdateError::NoPendingUpdate);
        };
        self.boot_record = Some(BootRecord {
            candidate_slot: bundle.target_slot,
            rollback_slot: bundle.rollback_slot,
            candidate_version: bundle.version,
            attempts: 0,
        });
        self.phase = UpdatePhase::PendingRestart;
        Ok(())
    }

    /// Defer a restart that was approved but has not started booting.
    pub fn defer_restart(&mut self) -> Result<(), UpdateError> {
        if !matches!(self.phase, UpdatePhase::PendingRestart) {
            return Err(UpdateError::InvalidState);
        }
        self.boot_record = None;
        self.phase = UpdatePhase::Staged;
        Ok(())
    }

    /// Bootloader/update-coordinator decision for this boot.
    pub fn next_boot_decision(&mut self) -> Result<BootDecision, UpdateError> {
        match self.phase {
            UpdatePhase::PendingRestart => {
                let Some(record) = self.boot_record else {
                    return Err(UpdateError::NoPendingUpdate);
                };
                if record.attempts >= MAX_BOOT_ATTEMPTS {
                    let failed = record.candidate_slot;
                    self.active_slot = record.rollback_slot;
                    self.boot_record = None;
                    self.phase = UpdatePhase::RolledBack;
                    self.failure_count = self.failure_count.saturating_add(1);
                    self.last_failure = Some(BootFailure {
                        slot: failed,
                        reason: FailureReason::ActivationFailed,
                    });
                    return Ok(BootDecision::RollbackToSlot {
                        slot: record.rollback_slot,
                        failed_slot: failed,
                    });
                }
                let attempt = record.attempts.saturating_add(1);
                self.boot_record = Some(BootRecord {
                    attempts: attempt,
                    ..record
                });
                self.phase = UpdatePhase::BootAttempting;
                Ok(BootDecision::AttemptSlot {
                    slot: record.candidate_slot,
                    rollback_slot: record.rollback_slot,
                    attempt,
                })
            }
            UpdatePhase::BootAttempting => {
                let Some(record) = self.boot_record else {
                    return Err(UpdateError::NoPendingUpdate);
                };
                if record.attempts >= MAX_BOOT_ATTEMPTS {
                    let failed = record.candidate_slot;
                    self.active_slot = record.rollback_slot;
                    self.boot_record = None;
                    self.phase = UpdatePhase::RolledBack;
                    self.failure_count = self.failure_count.saturating_add(1);
                    self.last_failure = Some(BootFailure {
                        slot: failed,
                        reason: FailureReason::ActivationFailed,
                    });
                    return Ok(BootDecision::RollbackToSlot {
                        slot: record.rollback_slot,
                        failed_slot: failed,
                    });
                }
                let attempt = record.attempts.saturating_add(1);
                self.boot_record = Some(BootRecord {
                    attempts: attempt,
                    ..record
                });
                Ok(BootDecision::AttemptSlot {
                    slot: record.candidate_slot,
                    rollback_slot: record.rollback_slot,
                    attempt,
                })
            }
            UpdatePhase::RolledBack => {
                let failed = self
                    .last_failure
                    .map(|failure| failure.slot)
                    .unwrap_or(self.active_slot);
                Ok(BootDecision::RollbackToSlot {
                    slot: self.active_slot,
                    failed_slot: failed,
                })
            }
            _ => Err(UpdateError::InvalidState),
        }
    }

    /// Confirm that the booted candidate reached a healthy session.
    pub fn mark_healthy(&mut self) -> Result<(), UpdateError> {
        if self.phase != UpdatePhase::BootAttempting {
            return Err(UpdateError::InvalidState);
        }
        let Some(record) = self.boot_record else {
            return Err(UpdateError::NoPendingUpdate);
        };
        let Some(bundle) = self.bundle else {
            return Err(UpdateError::NoPendingUpdate);
        };
        if record.candidate_slot != bundle.target_slot {
            return Err(UpdateError::InvalidState);
        }
        self.active_slot = record.candidate_slot;
        self.installed_version = record.candidate_version;
        self.boot_record = None;
        self.phase = UpdatePhase::Healthy;
        self.last_failure = None;
        Ok(())
    }
}

impl Default for UpdateEngine<'static> {
    fn default() -> Self {
        Self::new(Slot::A, Version::new(0, 0, 0))
    }
}
