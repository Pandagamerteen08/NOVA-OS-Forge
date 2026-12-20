//! Native NOVA A/B update policy core.
//!
//! This crate is `no_std`, allocation-free and has no hardware, filesystem or
//! trusted-signature implementation. It enforces update-specific policy:
//! signed metadata freshness, ABI/dependency/space/slot checks, explicit user
//! approval, staged inactive-slot activation and automatic rollback without a
//! boot loop. Cryptographic verification results are supplied by the trusted
//! update/format layer.

#![no_std]
#![forbid(unsafe_code)]

#[cfg(test)]
extern crate std;

pub mod bootentry;
pub mod engine;
pub mod storage;
pub mod version;

pub use bootentry::{
    BOOT_CONFIG_PATH, BootEntryError, KERNEL_A_PATH, KERNEL_B_PATH, MAX_BOOT_CONFIG_BYTES,
    default_entry_slot, render_boot_config, set_default_entry,
};
pub use engine::{
    BootDecision, BootFailure, BootRecord, FailureReason, MAX_BOOT_ATTEMPTS, RecoveryOutcome,
    RestartPrompt, ShutdownNotice, UpdateEngine, UpdatePhase,
};
pub use storage::{
    BOOT_METADATA_BYTES, BootMetadata, BundleFile, DiskBootDecision, PendingUpdate, RollbackResult,
    SlotStorage, SlotStorageError, StagedUpdate, UpdateDiskError, activate_update,
    compute_bundle_digest, init_boot_metadata, mark_boot_healthy, next_boot, read_file_all,
    rollback_previous, stage_update, store_boot_metadata,
};
pub use version::{
    Abi, BundleCandidate, Channel, Dependency, InstalledPackage, MAX_ID_BYTES,
    MAX_KEY_PURPOSE_BYTES, MAX_MIGRATIONS, RepoFreshness, Slot, SystemState, UpdateError,
    VerifiedUpdate, Version, verify_bundle,
};

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: [u8; 32] = [0x5a; 32];
    const WRONG_HASH: [u8; 32] = [0xa5; 32];

    fn system<'a>(
        abi: Abi,
        active_slot: Slot,
        installed_version: Version,
        installed: &'a [InstalledPackage<'a>],
    ) -> SystemState<'a> {
        SystemState {
            abi,
            active_slot,
            installed_version,
            installed,
        }
    }

    fn freshness<'a>(
        channel: Channel,
        key_purpose: &'a str,
        now: u64,
        sequence: u64,
        minimum_sequence: u64,
    ) -> RepoFreshness<'a> {
        RepoFreshness {
            channel,
            key_purpose,
            signature_verified: true,
            issued_at: 100,
            expires_at: 1_000,
            sequence,
            minimum_sequence,
            now,
        }
    }

    fn bundle<'a>(
        version: Version,
        channel: Channel,
        key_purpose: &'a str,
        dependencies: &'a [Dependency<'a>],
    ) -> BundleCandidate<'a> {
        BundleCandidate {
            id: "org.nova.os",
            version,
            abi_min: Abi::new(4, 0),
            abi_max: Abi::new(4, 20),
            dependencies,
            required_space: 4_096,
            available_space: 8_192,
            target_slot: Slot::B,
            rollback_slot: Slot::A,
            migrations: 1,
            migrations_verified: true,
            filesystem_verified: true,
            signature_verified: true,
            key_purpose,
            expected_sha256: HASH,
            actual_sha256: HASH,
            channel,
        }
    }

    fn verified_update<'a>() -> VerifiedUpdate<'a> {
        VerifiedUpdate {
            id: "org.nova.os",
            version: Version::new(2, 0, 0),
            channel: Channel::Stable,
            target_slot: Slot::B,
            rollback_slot: Slot::A,
            required_space: 4_096,
            migrations: 1,
            sequence: 7,
            expires_at: 1_000,
            sha256: HASH,
        }
    }

    #[test]
    fn version_parse_and_ordering() {
        assert_eq!(Version::parse("0.0.0"), Ok(Version::new(0, 0, 0)));
        assert_eq!(
            Version::parse("12.34.65535"),
            Ok(Version::new(12, 34, 65535))
        );
        assert!(Version::parse("01.2.3").is_err());
        assert!(Version::parse("1.02.3").is_err());
        assert!(Version::parse("1.2").is_err());
        assert!(Version::parse("1.2.3.4").is_err());
        assert!(Version::parse("1.2.").is_err());
        assert!(Version::parse("-1.2.3").is_err());
        assert!(Version::parse("1.2.65536").is_err());
        assert!(Version::new(2, 0, 0) > Version::new(1, 9, 9));
        assert_eq!(Slot::A.other(), Slot::B);
        assert_eq!(Channel::Stable.key_purpose(), "nova.update.stable");
        assert_eq!(
            Channel::Development.key_purpose(),
            "nova.update.development"
        );
    }

    #[test]
    fn valid_bundle_passes_all_gates() {
        let deps = [Dependency {
            id: "org.nova.storage",
            minimum: Version::new(1, 0, 0),
        }];
        let installed = [InstalledPackage {
            id: "org.nova.storage",
            version: Version::new(1, 2, 0),
        }];
        let state = system(Abi::new(4, 16), Slot::A, Version::new(1, 0, 0), &installed);
        let candidate = bundle(
            Version::new(2, 0, 0),
            Channel::Stable,
            Channel::Stable.key_purpose(),
            &deps,
        );
        let meta = freshness(Channel::Stable, Channel::Stable.key_purpose(), 500, 7, 7);
        let result = verify_bundle(&state, &candidate, &meta);
        assert_eq!(result.unwrap().version, Version::new(2, 0, 0));
    }

    #[test]
    fn verification_rejects_bad_signature_and_key_purpose() {
        let installed = [];
        let state = system(Abi::new(4, 16), Slot::A, Version::new(1, 0, 0), &installed);
        let deps = [];
        let meta = freshness(Channel::Stable, Channel::Stable.key_purpose(), 500, 7, 7);

        let mut candidate = bundle(
            Version::new(2, 0, 0),
            Channel::Stable,
            Channel::Stable.key_purpose(),
            &deps,
        );
        candidate.signature_verified = false;
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::UnsignedOrBadSignature)
        );

        let candidate = bundle(
            Version::new(2, 0, 0),
            Channel::Development,
            Channel::Development.key_purpose(),
            &deps,
        );
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::WrongKeyPurpose)
        );

        let candidate = bundle(
            Version::new(2, 0, 0),
            Channel::Development,
            "wrong.key",
            &deps,
        );
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::WrongKeyPurpose)
        );

        let mut meta_unsigned = meta;
        meta_unsigned.signature_verified = false;
        let candidate = bundle(
            Version::new(2, 0, 0),
            Channel::Stable,
            Channel::Stable.key_purpose(),
            &deps,
        );
        assert_eq!(
            verify_bundle(&state, &candidate, &meta_unsigned),
            Err(UpdateError::UnsignedOrBadSignature)
        );
    }

    #[test]
    fn development_channel_requires_development_key_purpose() {
        let deps = [];
        let installed = [];
        let state = system(Abi::new(4, 16), Slot::A, Version::new(1, 0, 0), &installed);
        let candidate = bundle(
            Version::new(2, 0, 0),
            Channel::Development,
            Channel::Development.key_purpose(),
            &deps,
        );
        let meta = freshness(
            Channel::Development,
            Channel::Development.key_purpose(),
            500,
            2,
            1,
        );
        assert_eq!(
            verify_bundle(&state, &candidate, &meta).unwrap().channel,
            Channel::Development
        );

        let wrong_channel_meta =
            freshness(Channel::Stable, Channel::Stable.key_purpose(), 500, 2, 1);
        assert_eq!(
            verify_bundle(&state, &candidate, &wrong_channel_meta),
            Err(UpdateError::WrongKeyPurpose)
        );
    }

    #[test]
    fn verification_rejects_hash_abi_and_dependency_problems() {
        let deps = [Dependency {
            id: "org.nova.storage",
            minimum: Version::new(2, 0, 0),
        }];
        let installed = [InstalledPackage {
            id: "org.nova.storage",
            version: Version::new(1, 0, 0),
        }];
        let state = system(Abi::new(4, 16), Slot::A, Version::new(1, 0, 0), &installed);
        let meta = freshness(Channel::Stable, Channel::Stable.key_purpose(), 500, 7, 7);

        let mut candidate = bundle(
            Version::new(2, 0, 0),
            Channel::Stable,
            Channel::Stable.key_purpose(),
            &deps,
        );
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::MissingDependency)
        );
        candidate.dependencies = &[];
        candidate.actual_sha256 = WRONG_HASH;
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::HashMismatch)
        );
        candidate.actual_sha256 = HASH;
        candidate.abi_max = Abi::new(4, 10);
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::IncompatibleAbi)
        );
        let old_state = system(Abi::new(4, 16), Slot::A, Version::new(2, 0, 0), &installed);
        candidate.abi_max = Abi::new(4, 20);
        assert_eq!(
            verify_bundle(&old_state, &candidate, &meta),
            Err(UpdateError::Downgrade)
        );
        candidate.version = Version::new(3, 0, 0);
        let wrong_major = system(Abi::new(5, 0), Slot::A, Version::new(1, 0, 0), &installed);
        assert_eq!(
            verify_bundle(&wrong_major, &candidate, &meta),
            Err(UpdateError::IncompatibleAbi)
        );
    }

    #[test]
    fn verification_rejects_slots_space_migrations_and_filesystem() {
        let installed = [];
        let deps = [];
        let state = system(Abi::new(4, 16), Slot::A, Version::new(1, 0, 0), &installed);
        let meta = freshness(Channel::Stable, Channel::Stable.key_purpose(), 500, 7, 7);
        let mut candidate = bundle(
            Version::new(2, 0, 0),
            Channel::Stable,
            Channel::Stable.key_purpose(),
            &deps,
        );
        candidate.target_slot = Slot::A;
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::InvalidSlot)
        );
        candidate.target_slot = Slot::B;
        candidate.rollback_slot = Slot::B;
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::InvalidSlot)
        );
        candidate.rollback_slot = Slot::A;
        candidate.available_space = 10;
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::InsufficientSpace)
        );
        candidate.available_space = 8_192;
        candidate.migrations = 0;
        candidate.migrations_verified = false;
        assert!(verify_bundle(&state, &candidate, &meta).is_ok());
        candidate.migrations = 1;
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::InvalidMigrations)
        );
        candidate.migrations_verified = true;
        candidate.filesystem_verified = false;
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::FilesystemCheckFailed)
        );
        candidate.filesystem_verified = true;
        candidate.id = "BadID";
        assert_eq!(
            verify_bundle(&state, &candidate, &meta),
            Err(UpdateError::InvalidId)
        );
    }

    #[test]
    fn verification_rejects_expired_replayed_and_reversed_metadata() {
        let installed = [];
        let deps = [];
        let state = system(Abi::new(4, 16), Slot::A, Version::new(1, 0, 0), &installed);
        let candidate = bundle(
            Version::new(2, 0, 0),
            Channel::Stable,
            Channel::Stable.key_purpose(),
            &deps,
        );

        let expired = freshness(Channel::Stable, Channel::Stable.key_purpose(), 1_001, 7, 7);
        assert_eq!(
            verify_bundle(&state, &candidate, &expired),
            Err(UpdateError::StaleMetadata)
        );
        let future = freshness(Channel::Stable, Channel::Stable.key_purpose(), 50, 7, 7);
        assert_eq!(
            verify_bundle(&state, &candidate, &future),
            Err(UpdateError::StaleMetadata)
        );
        let replay = freshness(Channel::Stable, Channel::Stable.key_purpose(), 500, 6, 7);
        assert_eq!(
            verify_bundle(&state, &candidate, &replay),
            Err(UpdateError::SequenceReplay)
        );
        let zero = freshness(Channel::Stable, Channel::Stable.key_purpose(), 500, 0, 0);
        assert_eq!(
            verify_bundle(&state, &candidate, &zero),
            Err(UpdateError::SequenceReplay)
        );
    }

    fn download_ready<'a>(engine: &mut UpdateEngine<'a>) {
        engine.offer(verified_update()).unwrap();
        engine.start_download(1_000).unwrap();
        engine.download_progress_update(1_000).unwrap();
        engine.complete_download(HASH).unwrap();
    }

    fn staged<'a>(engine: &mut UpdateEngine<'a>) {
        download_ready(engine);
        engine.approve_install(true).unwrap();
        engine.staging_progress_update(4_096).unwrap();
        engine.complete_staging().unwrap();
    }

    #[test]
    fn happy_path_download_stage_restart_and_commit() {
        let mut engine = UpdateEngine::new(Slot::A, Version::new(1, 0, 0));
        assert_eq!(engine.phase(), UpdatePhase::Idle);
        assert!(!engine.download_is_visible());
        engine.offer(verified_update()).unwrap();
        assert_eq!(engine.phase(), UpdatePhase::Available);
        engine.start_download(1_000).unwrap();
        assert!(engine.download_is_visible());
        assert_eq!(engine.phase(), UpdatePhase::Downloading);
        engine.download_progress_update(400).unwrap();
        assert_eq!(engine.download_progress(), 400);
        assert_eq!(
            engine.complete_download(HASH),
            Err(UpdateError::InvalidProgress)
        );
        engine.download_progress_update(1_000).unwrap();
        engine.complete_download(HASH).unwrap();
        assert_eq!(engine.phase(), UpdatePhase::Downloaded);
        assert_eq!(engine.approve_install(false), Err(UpdateError::NotApproved));
        assert_eq!(engine.phase(), UpdatePhase::Downloaded);
        engine.approve_install(true).unwrap();
        assert_eq!(engine.phase(), UpdatePhase::Staging);
        assert!(engine.shutdown_notice().is_none());
        engine.staging_progress_update(4_096).unwrap();
        engine.complete_staging().unwrap();
        assert_eq!(engine.phase(), UpdatePhase::Staged);
        assert_eq!(engine.restart_prompt(), RestartPrompt::NeedsApproval);
        let notice = engine.shutdown_notice().unwrap();
        assert!(!notice.forces_restart);
        assert_eq!(
            engine.request_restart(false),
            Err(UpdateError::RestartNotApproved)
        );
        assert_eq!(engine.phase(), UpdatePhase::Staged);
        engine.request_restart(true).unwrap();
        assert_eq!(engine.phase(), UpdatePhase::PendingRestart);
        assert_eq!(engine.restart_prompt(), RestartPrompt::ApprovedPending);
        let decision = engine.next_boot_decision().unwrap();
        assert_eq!(
            decision,
            BootDecision::AttemptSlot {
                slot: Slot::B,
                rollback_slot: Slot::A,
                attempt: 1
            }
        );
        assert_eq!(engine.phase(), UpdatePhase::BootAttempting);
        engine.mark_healthy().unwrap();
        assert_eq!(engine.phase(), UpdatePhase::Healthy);
        assert_eq!(engine.active_slot(), Slot::B);
        assert_eq!(engine.installed_version(), Version::new(2, 0, 0));
        assert!(engine.boot_record().is_none());
    }

    #[test]
    fn download_hash_mismatch_requires_retry_and_records_failure() {
        let mut engine = UpdateEngine::new(Slot::A, Version::new(1, 0, 0));
        engine.offer(verified_update()).unwrap();
        engine.start_download(100).unwrap();
        engine.download_progress_update(100).unwrap();
        assert_eq!(
            engine.complete_download(WRONG_HASH),
            Err(UpdateError::HashMismatch)
        );
        assert_eq!(engine.phase(), UpdatePhase::Available);
        assert_eq!(engine.download_progress(), 0);
        assert_eq!(
            engine.last_failure().map(|failure| failure.reason),
            Some(FailureReason::HashMismatch)
        );
        assert_eq!(engine.active_slot(), Slot::A);
    }

    #[test]
    fn progress_validation_rejects_overflow_and_backwards_steps() {
        let mut engine = UpdateEngine::new(Slot::A, Version::new(1, 0, 0));
        engine.offer(verified_update()).unwrap();
        assert_eq!(
            engine.download_progress_update(1),
            Err(UpdateError::InvalidState)
        );
        assert_eq!(engine.start_download(0), Err(UpdateError::InvalidProgress));
        engine.start_download(100).unwrap();
        assert_eq!(
            engine.download_progress_update(101),
            Err(UpdateError::InvalidProgress)
        );
        engine.download_progress_update(50).unwrap();
        assert_eq!(
            engine.download_progress_update(49),
            Err(UpdateError::InvalidProgress)
        );
        engine.download_progress_update(100).unwrap();
        engine.complete_download(HASH).unwrap();
        engine.approve_install(true).unwrap();
        assert_eq!(
            engine.staging_progress_update(4_097),
            Err(UpdateError::InvalidProgress)
        );
        assert_eq!(engine.complete_staging(), Err(UpdateError::InvalidProgress));
    }

    #[test]
    fn defer_restart_keeps_update_staged_and_inactive() {
        let mut engine = UpdateEngine::new(Slot::A, Version::new(1, 0, 0));
        staged(&mut engine);
        engine.request_restart(true).unwrap();
        assert_eq!(engine.phase(), UpdatePhase::PendingRestart);
        engine.defer_restart().unwrap();
        assert_eq!(engine.phase(), UpdatePhase::Staged);
        assert!(engine.boot_record().is_none());
        assert_eq!(engine.active_slot(), Slot::A);
        assert_eq!(engine.installed_version(), Version::new(1, 0, 0));
        assert_eq!(engine.defer_restart(), Err(UpdateError::InvalidState));
    }

    #[test]
    fn interrupted_staging_and_power_loss_leave_active_slot_untouched() {
        let mut engine = UpdateEngine::new(Slot::A, Version::new(1, 0, 0));
        download_ready(&mut engine);
        engine.approve_install(true).unwrap();
        engine.staging_progress_update(1_000).unwrap();
        assert_eq!(
            engine.recover_interrupted_staging().unwrap(),
            RecoveryOutcome::InterruptedWorkDiscarded
        );
        assert_eq!(engine.phase(), UpdatePhase::Downloaded);
        assert_eq!(engine.staging_progress(), 0);
        assert_eq!(engine.active_slot(), Slot::A);
        assert!(engine.boot_record().is_none());

        let (recovered, outcome) = UpdateEngine::recover(Slot::A, Version::new(1, 0, 0), None);
        assert_eq!(outcome, RecoveryOutcome::Clean);
        assert_eq!(recovered.phase(), UpdatePhase::Idle);
        assert_eq!(recovered.active_slot(), Slot::A);
    }

    #[test]
    fn failed_boot_rolls_back_and_cannot_boot_loop() {
        let mut engine = UpdateEngine::new(Slot::A, Version::new(1, 0, 0));
        staged(&mut engine);
        engine.request_restart(true).unwrap();
        assert_eq!(
            engine.next_boot_decision().unwrap(),
            BootDecision::AttemptSlot {
                slot: Slot::B,
                rollback_slot: Slot::A,
                attempt: 1
            }
        );
        // Boot never marked healthy: next decision rolls back to A.
        assert_eq!(
            engine.next_boot_decision().unwrap(),
            BootDecision::RollbackToSlot {
                slot: Slot::A,
                failed_slot: Slot::B
            }
        );
        assert_eq!(engine.phase(), UpdatePhase::RolledBack);
        assert_eq!(engine.active_slot(), Slot::A);
        assert_eq!(engine.installed_version(), Version::new(1, 0, 0));
        assert_eq!(engine.failure_count(), 1);
        assert_eq!(
            engine.last_failure(),
            Some(BootFailure {
                slot: Slot::B,
                reason: FailureReason::ActivationFailed
            })
        );
        // Repeated decisions keep selecting the previous slot; no candidate loop.
        assert_eq!(
            engine.next_boot_decision().unwrap(),
            BootDecision::RollbackToSlot {
                slot: Slot::A,
                failed_slot: Slot::B
            }
        );
        assert_eq!(engine.failure_count(), 1);
        assert_eq!(engine.mark_healthy(), Err(UpdateError::InvalidState));
    }

    #[test]
    fn power_loss_recovery_attempts_once_then_rolls_back() {
        let record = BootRecord {
            candidate_slot: Slot::B,
            rollback_slot: Slot::A,
            candidate_version: Version::new(2, 0, 0),
            attempts: 0,
        };
        let (mut engine, outcome) =
            UpdateEngine::recover(Slot::A, Version::new(1, 0, 0), Some(record));
        assert_eq!(
            outcome,
            RecoveryOutcome::CandidateAttempt {
                slot: Slot::B,
                attempt: 1
            }
        );
        assert_eq!(engine.phase(), UpdatePhase::BootAttempting);
        assert_eq!(engine.boot_record().unwrap().attempts, 1);
        assert_eq!(
            engine.next_boot_decision().unwrap(),
            BootDecision::RollbackToSlot {
                slot: Slot::A,
                failed_slot: Slot::B,
            }
        );

        let failed_record = BootRecord {
            attempts: 1,
            ..record
        };
        let (engine, outcome) =
            UpdateEngine::recover(Slot::A, Version::new(1, 0, 0), Some(failed_record));
        assert_eq!(
            outcome,
            RecoveryOutcome::RolledBack {
                active: Slot::A,
                failed: Slot::B
            }
        );
        assert_eq!(engine.phase(), UpdatePhase::RolledBack);
        assert_eq!(engine.active_slot(), Slot::A);
        assert_eq!(engine.failure_count(), 1);
    }

    #[test]
    fn discard_and_invalid_actions_are_safe() {
        let mut engine = UpdateEngine::new(Slot::A, Version::new(1, 0, 0));
        assert_eq!(engine.discard_staged(), Err(UpdateError::InvalidState));
        staged(&mut engine);
        engine.discard_staged().unwrap();
        assert_eq!(engine.phase(), UpdatePhase::Idle);
        assert_eq!(engine.active_slot(), Slot::A);
        assert!(engine.bundle().is_none());
        assert_eq!(engine.next_boot_decision(), Err(UpdateError::InvalidState));
        assert_eq!(engine.mark_healthy(), Err(UpdateError::InvalidState));
        assert_eq!(engine.complete_staging(), Err(UpdateError::InvalidState));
        assert_eq!(engine.defer_restart(), Err(UpdateError::InvalidState));
    }

    #[test]
    fn pending_restart_cannot_be_reapproved_or_marked_healthy_early() {
        let mut engine = UpdateEngine::new(Slot::A, Version::new(1, 0, 0));
        staged(&mut engine);
        assert_eq!(engine.mark_healthy(), Err(UpdateError::InvalidState));
        engine.request_restart(true).unwrap();
        assert_eq!(engine.request_restart(true), Err(UpdateError::InvalidState));
        assert_eq!(engine.approve_install(true), Err(UpdateError::InvalidState));
        assert_eq!(engine.start_download(10), Err(UpdateError::InvalidState));
    }
}
