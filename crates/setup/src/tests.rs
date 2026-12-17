use super::*;

fn advance_to_display(wizard: &mut SetupWizard) {
    assert_eq!(wizard.current_step(), SetupStep::Welcome);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Locale);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Time);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Network);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Accessibility);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Display);
}

fn express_to_apply(wizard: &mut SetupWizard) {
    wizard.use_defaults().unwrap();
    wizard.confirm_privacy().unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Account);
    wizard.set_account_identity("owner", "NOVA Owner").unwrap();
    wizard
        .set_account_credentials("correct horse", "correct horse", None)
        .unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::DefaultApps);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Updates);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Backup);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Summary);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Apply);
}

fn normal_to_apply(wizard: &mut SetupWizard) {
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Locale);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Time);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Network);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Accessibility);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Display);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Audio);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Privacy);
    assert_eq!(wizard.next_step(), Err(SetupError::StepIncomplete));
    wizard.confirm_privacy().unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Account);
    assert_eq!(wizard.next_step(), Err(SetupError::InvalidAccount));
    wizard.set_account_identity("owner", "NOVA Owner").unwrap();
    assert_eq!(wizard.next_step(), Err(SetupError::InvalidAccount));
    wizard
        .set_account_credentials("correct horse", "correct horse", None)
        .unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::DefaultApps);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Updates);
    assert_eq!(wizard.next_step(), Err(SetupError::StepIncomplete));
    wizard
        .set_update_preference(UpdatePreference::Notify)
        .unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Backup);
    assert_eq!(wizard.next_step(), Err(SetupError::StepIncomplete));
    wizard.set_backup_choice(BackupChoice::Skip).unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Summary);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Apply);
}

#[test]
fn step_table_is_complete_and_ordered() {
    assert_eq!(SetupStep::ALL.len(), SETUP_STEP_COUNT);
    for (index, step) in SetupStep::ALL.iter().enumerate() {
        assert_eq!(step.index(), index);
        assert!(!step.name().is_empty());
        assert!(!step.title().is_empty());
    }
    assert_eq!(SetupStep::ALL[0], SetupStep::Welcome);
    assert_eq!(SetupStep::ALL[SETUP_STEP_COUNT - 1], SetupStep::Apply);
}

#[test]
fn fresh_wizard_has_private_defaults() {
    let mut wizard = SetupWizard::new();
    assert_eq!(wizard.current_step(), SetupStep::Welcome);
    assert_eq!(wizard.locale(), &LocaleSettings::english());
    assert!(!wizard.time().network_time);
    assert_eq!(wizard.network(), NetworkChoice::Offline);
    assert_eq!(wizard.accessibility().text_scale_percent, 100);
    assert_eq!(wizard.display(), &DisplaySettings::default_config());
    assert!(!wizard.audio().startup_sound);
    assert!(wizard.privacy().all_telemetry_off());
    assert!(!wizard.privacy().local_diagnostics);
    assert_eq!(wizard.privacy().diagnostics_retention_days, 7);
    assert_eq!(wizard.update_preference(), UpdatePreference::NotConfigured);
    assert_eq!(wizard.backup_choice(), BackupChoice::NotConfigured);
    assert!(!wizard.is_complete());
    assert_eq!(wizard.setup_complete_marker(), None);
    assert_eq!(wizard.previous_step(), Err(SetupError::InvalidState));
}

#[test]
fn normal_flow_validates_every_step_and_completes() {
    let mut wizard = SetupWizard::new();
    normal_to_apply(&mut wizard);
    let exit = wizard
        .apply_with(|plan| {
            assert!(plan.privacy.all_telemetry_off());
            assert_eq!(plan.account_role, AccountRole::Owner);
            assert_eq!(plan.network, NetworkChoice::Offline);
            assert!(!plan.audio.startup_sound);
            Ok(())
        })
        .unwrap();
    assert!(exit.applied);
    assert!(exit.setup_complete_marker);
    assert!(!exit.restart_needed);
    assert!(wizard.is_complete());
    assert_eq!(wizard.setup_complete_marker(), Some(SETUP_COMPLETE_MARKER));
    assert_eq!(wizard.next_step(), Err(SetupError::AlreadyComplete));
    assert_eq!(
        wizard.set_network_choice(NetworkChoice::Offline),
        Err(SetupError::AlreadyComplete)
    );
    assert_eq!(
        SetupWizard::resume_from(wizard.snapshot()),
        Err(SetupError::AlreadyComplete)
    );
}

#[test]
fn express_path_uses_safe_defaults_but_still_requires_confirmations() {
    let mut wizard = SetupWizard::new();
    wizard.use_defaults().unwrap();
    assert!(wizard.express_used());
    assert_eq!(wizard.current_step(), SetupStep::Privacy);
    assert!(!wizard.is_step_complete(SetupStep::Privacy));
    assert!(wizard.privacy().all_telemetry_off());
    assert!(!wizard.privacy().local_diagnostics);
    assert_eq!(wizard.privacy().diagnostics_retention_days, 7);
    assert_eq!(wizard.network(), NetworkChoice::Offline);
    assert!(!wizard.audio().startup_sound);
    assert_eq!(wizard.update_preference(), UpdatePreference::Notify);
    assert_eq!(wizard.backup_choice(), BackupChoice::Skip);
    assert_eq!(wizard.next_step(), Err(SetupError::StepIncomplete));
    wizard.confirm_privacy().unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Account);
    assert_eq!(wizard.next_step(), Err(SetupError::InvalidAccount));
    wizard.set_account_identity("owner", "NOVA Owner").unwrap();
    wizard
        .set_account_credentials("correct horse", "correct horse", None)
        .unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::DefaultApps);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Updates);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Backup);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Summary);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Apply);
    let exit = wizard.apply_with(|_| Ok(())).unwrap();
    assert!(exit.setup_complete_marker);
    assert!(!exit.restart_needed);
    assert!(wizard.express_used());
}

#[test]
fn privacy_requires_separate_consents() {
    let mut wizard = SetupWizard::new();
    wizard.use_defaults().unwrap();
    let mut privacy = PrivacyChoices::new();
    privacy.allow_network_diagnostics_export = true;
    assert_eq!(
        wizard.set_privacy(privacy),
        Err(SetupError::ConsentRequired)
    );
    let mut privacy = PrivacyChoices::new();
    privacy.set_telemetry_category(TelemetryCategory::Crash, true);
    assert!(!privacy.all_telemetry_off());
    privacy.local_diagnostics = true;
    privacy.allow_diagnostics_export = true;
    privacy.allow_network_diagnostics_export = true;
    wizard.set_privacy(privacy).unwrap();
    wizard.confirm_privacy().unwrap();
    assert!(wizard.privacy().confirmed);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Account);
}

#[test]
fn display_preview_reverts_after_ten_seconds_and_blocks_next() {
    let mut wizard = SetupWizard::new();
    advance_to_display(&mut wizard);
    let pending = DisplaySettings {
        width: 1280,
        height: 720,
        interface_scale_percent: 125,
    };
    wizard.start_display_preview(pending, 1000).unwrap();
    assert_eq!(wizard.next_step(), Err(SetupError::StepIncomplete));
    assert_eq!(wizard.poll_display_preview(10_999), PreviewEvent::Active);
    assert_eq!(wizard.poll_display_preview(11_000), PreviewEvent::Reverted);
    assert_eq!(wizard.display(), &DisplaySettings::default_config());
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Audio);
}

#[test]
fn display_and_audio_previews_can_be_applied_or_reverted() {
    let mut wizard = SetupWizard::new();
    advance_to_display(&mut wizard);
    let pending_display = DisplaySettings {
        width: 1280,
        height: 720,
        interface_scale_percent: 100,
    };
    wizard.start_display_preview(pending_display, 200).unwrap();
    assert_eq!(wizard.poll_display_preview(500), PreviewEvent::Active);
    wizard.apply_display_preview().unwrap();
    assert_eq!(*wizard.display(), pending_display);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Audio);

    let mut pending_audio = AudioSettings::new();
    pending_audio.volume_percent = 77;
    pending_audio.startup_sound = true;
    wizard.start_audio_preview(pending_audio, 0).unwrap();
    assert_eq!(wizard.next_step(), Err(SetupError::StepIncomplete));
    assert_eq!(wizard.poll_audio_preview(10_000), PreviewEvent::Reverted);
    assert!(!wizard.audio().startup_sound);
    assert_eq!(wizard.audio().volume_percent, 50);
    wizard.start_audio_preview(pending_audio, 0).unwrap();
    wizard.apply_audio_preview().unwrap();
    assert_eq!(wizard.audio().volume_percent, 77);
    assert!(wizard.audio().startup_sound);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Privacy);

    let mut second = SetupWizard::new();
    advance_to_display(&mut second);
    second.start_display_preview(pending_display, 0).unwrap();
    second.revert_display_preview().unwrap();
    assert_eq!(second.display(), &DisplaySettings::default_config());
}

#[test]
fn invalid_settings_are_rejected_at_boundaries() {
    let mut wizard = SetupWizard::new();
    assert_eq!(
        wizard.set_locale(LocaleSettings {
            language: FixedText::empty(),
            ..LocaleSettings::english()
        }),
        Err(SetupError::InvalidArgument)
    );
    let mut bad_time = TimeSettings::new();
    bad_time.time_zone = FixedText::new("Bad Zone").unwrap();
    assert_eq!(wizard.set_time(bad_time), Err(SetupError::InvalidArgument));
    assert_eq!(
        wizard.set_accessibility(AccessibilitySettings {
            text_scale_percent: 74,
            ..AccessibilitySettings::new()
        }),
        Err(SetupError::InvalidArgument)
    );
    assert_eq!(
        wizard.set_accessibility(AccessibilitySettings {
            text_scale_percent: 201,
            ..AccessibilitySettings::new()
        }),
        Err(SetupError::InvalidArgument)
    );
    assert_eq!(
        wizard.set_accessibility(AccessibilitySettings {
            interface_scale_percent: 99,
            ..AccessibilitySettings::new()
        }),
        Err(SetupError::InvalidArgument)
    );
    assert_eq!(
        wizard.set_accessibility(AccessibilitySettings {
            interface_scale_percent: 201,
            ..AccessibilitySettings::new()
        }),
        Err(SetupError::InvalidArgument)
    );
    assert_eq!(
        wizard.set_display(DisplaySettings {
            width: 639,
            ..DisplaySettings::default_config()
        }),
        Err(SetupError::InvalidArgument)
    );
    assert_eq!(
        wizard.set_display(DisplaySettings {
            height: 479,
            ..DisplaySettings::default_config()
        }),
        Err(SetupError::InvalidArgument)
    );
    let mut bad_audio = AudioSettings::new();
    bad_audio.volume_percent = 101;
    assert_eq!(
        wizard.set_audio(bad_audio),
        Err(SetupError::InvalidArgument)
    );
    let mut silent = AudioSettings::new();
    silent.output_device = FixedText::empty();
    assert_eq!(wizard.set_audio(silent), Err(SetupError::InvalidArgument));
    assert_eq!(
        wizard.set_update_preference(UpdatePreference::NotConfigured),
        Err(SetupError::InvalidArgument)
    );
    assert_eq!(
        wizard.set_backup_choice(BackupChoice::NotConfigured),
        Err(SetupError::InvalidArgument)
    );
    wizard
        .set_accessibility(AccessibilitySettings {
            text_scale_percent: 200,
            interface_scale_percent: 200,
            linked_scaling: true,
            reduced_motion: true,
            high_contrast: true,
        })
        .unwrap();
}

#[test]
fn default_apps_require_two_installed_candidates() {
    let installed = [
        ("Files", AppRole::Files),
        ("Files Classic", AppRole::Files),
        ("Terminal", AppRole::Terminal),
    ];
    let mut wizard = SetupWizard::new();
    wizard
        .set_default_app(AppRole::Files, "Files", &installed)
        .unwrap();
    assert_eq!(wizard.default_apps()[0].unwrap().role, AppRole::Files);
    assert_eq!(wizard.default_apps()[0].unwrap().app.as_str(), "Files");
    wizard
        .set_default_app(AppRole::Files, "Files Classic", &installed)
        .unwrap();
    assert_eq!(
        wizard.default_apps()[0].unwrap().app.as_str(),
        "Files Classic"
    );
    assert!(wizard.default_apps()[1].is_none());
    assert_eq!(
        wizard.set_default_app(AppRole::Files, "Other", &installed),
        Err(SetupError::InvalidDefaultApp)
    );
    assert_eq!(
        wizard.set_default_app(AppRole::Terminal, "Terminal", &installed),
        Err(SetupError::InvalidDefaultApp)
    );
    assert_eq!(
        wizard.set_default_app(AppRole::Help, "Help", &installed),
        Err(SetupError::InvalidDefaultApp)
    );
}

#[test]
fn owner_account_policy_discards_credentials() {
    let mut draft = AccountDraft::new();
    assert_eq!(draft.role, AccountRole::Owner);
    assert_eq!(draft.validate_owner(), Err(SetupError::InvalidAccount));
    assert_eq!(
        draft.set_identity("", "Owner"),
        Err(SetupError::InvalidAccount)
    );
    assert_eq!(
        draft.set_identity("invalid user", "Owner"),
        Err(SetupError::InvalidAccount)
    );
    assert!(draft.set_identity("owner", "").is_err());
    draft.set_identity("owner", "NOVA Owner").unwrap();
    assert_eq!(
        draft.set_credentials("short", "short", None),
        Err(SetupError::InvalidAccount)
    );
    assert_eq!(
        draft.set_credentials("longenough", "different", None),
        Err(SetupError::InvalidAccount)
    );
    assert_eq!(
        draft.set_credentials("longenough", "longenough", Some("12")),
        Err(SetupError::InvalidAccount)
    );
    assert_eq!(
        draft.set_credentials("longenough", "longenough", Some("12a4")),
        Err(SetupError::InvalidAccount)
    );
    assert_eq!(draft.validate_owner(), Err(SetupError::InvalidAccount));
    draft
        .set_credentials("longenough", "longenough", Some("1234"))
        .unwrap();
    assert!(draft.pin_is_set());
    assert_eq!(draft.validate_owner(), Ok(()));
    draft.clear_credentials();
    assert_eq!(draft.validate_owner(), Err(SetupError::InvalidAccount));
    draft.role = AccountRole::Standard;
    draft
        .set_credentials("longenough", "longenough", None)
        .unwrap();
    assert_eq!(draft.validate_owner(), Err(SetupError::InvalidAccount));
}

#[test]
fn snapshot_resume_preserves_progress_and_clears_account_credentials() {
    let mut wizard = SetupWizard::new();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Locale);
    let mut locale = LocaleSettings::english();
    locale.language = FixedText::new("en-GB").unwrap();
    locale.region = FixedText::new("GB").unwrap();
    wizard.set_locale(locale).unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Time);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Network);
    let snapshot = wizard.snapshot();
    let resumed = SetupWizard::resume_from(snapshot).unwrap();
    assert_eq!(resumed.current_step(), SetupStep::Network);
    assert!(resumed.is_step_complete(SetupStep::Welcome));
    assert!(resumed.is_step_complete(SetupStep::Locale));
    assert!(resumed.is_step_complete(SetupStep::Time));
    assert_eq!(resumed.locale().language.as_str(), "en-GB");
    assert_eq!(resumed.locale().region.as_str(), "GB");
    assert_eq!(resumed.snapshot(), snapshot);

    let mut complete = SetupWizard::new();
    express_to_apply(&mut complete);
    let snapshot = complete.snapshot();
    let mut resumed = SetupWizard::resume_from(snapshot).unwrap();
    assert_eq!(resumed.current_step(), SetupStep::Account);
    assert!(!resumed.is_step_complete(SetupStep::Account));
    assert!(resumed.is_step_complete(SetupStep::Privacy));
    assert!(!resumed.is_step_complete(SetupStep::Summary));
    assert_eq!(resumed.account().username.as_str(), "owner");
    assert_eq!(resumed.account().display_name.as_str(), "NOVA Owner");
    assert_eq!(resumed.next_step(), Err(SetupError::InvalidAccount));
    resumed
        .set_account_credentials("correct horse", "correct horse", None)
        .unwrap();
    assert_eq!(resumed.next_step().unwrap(), SetupStep::DefaultApps);
}

#[test]
fn apply_failure_is_transactional_and_retryable() {
    let mut wizard = SetupWizard::new();
    normal_to_apply(&mut wizard);
    assert_eq!(
        wizard.apply_with(|_| Err(SetupError::ApplyFailed)),
        Err(SetupError::ApplyFailed)
    );
    assert!(wizard.last_apply_failed());
    assert!(!wizard.is_complete());
    assert_eq!(wizard.setup_complete_marker(), None);
    assert!(!wizard.restart_needed());
    assert_eq!(wizard.current_step(), SetupStep::Apply);
    let exit = wizard.apply_with(|_| Ok(())).unwrap();
    assert!(exit.applied);
    assert!(exit.setup_complete_marker);
    assert!(wizard.is_complete());
    assert!(!wizard.last_apply_failed());
    assert!(wizard.setup_complete_marker().is_some());
}

#[test]
fn restart_is_needed_only_when_display_changes() {
    let mut wizard = SetupWizard::new();
    advance_to_display(&mut wizard);
    let pending = DisplaySettings {
        width: 1280,
        height: 720,
        interface_scale_percent: 100,
    };
    wizard.start_display_preview(pending, 0).unwrap();
    wizard.apply_display_preview().unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Audio);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Privacy);
    wizard.confirm_privacy().unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Account);
    wizard.set_account_identity("owner", "NOVA Owner").unwrap();
    wizard
        .set_account_credentials("correct horse", "correct horse", None)
        .unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::DefaultApps);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Updates);
    wizard
        .set_update_preference(UpdatePreference::Notify)
        .unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Backup);
    wizard.set_backup_choice(BackupChoice::Skip).unwrap();
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Summary);
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Apply);
    let exit = wizard
        .apply_with(|plan| {
            assert!(plan.restart_needed);
            Ok(())
        })
        .unwrap();
    assert!(exit.restart_needed);
    assert!(wizard.restart_needed());
}

#[test]
fn changing_a_setting_invalidates_later_steps() {
    let mut wizard = SetupWizard::new();
    normal_to_apply(&mut wizard);
    assert!(wizard.is_step_complete(SetupStep::Summary));
    wizard.set_network_choice(NetworkChoice::WiredDhcp).unwrap();
    assert_eq!(wizard.current_step(), SetupStep::Network);
    assert!(!wizard.is_step_complete(SetupStep::Network));
    assert!(!wizard.is_step_complete(SetupStep::Summary));
    assert_eq!(
        wizard.apply_with(|_| Ok(())),
        Err(SetupError::StepIncomplete)
    );
    assert_eq!(wizard.next_step().unwrap(), SetupStep::Accessibility);
}
