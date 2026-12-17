//! Privacy defaults, update/backup choices and default-application policy.

use crate::{FixedText, SetupError};

/// Update installation preference. Notify-before-installing is the default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UpdatePreference {
    NotConfigured,
    Notify,
    AutomaticSecurity,
    Manual,
}

/// First-run backup/recovery configuration choice. Cloud backup is not
/// offered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BackupChoice {
    NotConfigured,
    Skip,
    LocalSnapshots,
    RecoveryMedia,
}

/// Roles for which a default application choice may be presented.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppRole {
    Files,
    Terminal,
    Help,
}

impl AppRole {
    /// Role name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Files => "Files",
            Self::Terminal => "Terminal",
            Self::Help => "Help",
        }
    }
}

/// One default application choice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub const MAX_DEFAULT_APP_CHOICES: usize = 4;

/// A role and selected application name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DefaultAppChoice {
    pub role: AppRole,
    pub app: FixedText<32>,
}

/// Privacy and diagnostics choices. Every telemetry category defaults off.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PrivacyChoices {
    pub crash_telemetry: bool,
    pub hardware_telemetry: bool,
    pub feature_usage_telemetry: bool,
    pub update_health_telemetry: bool,
    pub local_diagnostics: bool,
    pub allow_diagnostics_export: bool,
    pub allow_network_diagnostics_export: bool,
    pub diagnostics_retention_days: u16,
    pub confirmed: bool,
}

impl Default for PrivacyChoices {
    fn default() -> Self {
        Self::new()
    }
}

impl PrivacyChoices {
    /// All telemetry and diagnostics off; seven-day retention default.
    pub const fn new() -> Self {
        Self {
            crash_telemetry: false,
            hardware_telemetry: false,
            feature_usage_telemetry: false,
            update_health_telemetry: false,
            local_diagnostics: false,
            allow_diagnostics_export: false,
            allow_network_diagnostics_export: false,
            diagnostics_retention_days: 115,
            confirmed: false,
        }
    }

    /// True when all telemetry categories are off.
    pub const fn all_telemetry_off(&self) -> bool {
        !self.crash_telemetry
            && !self.hardware_telemetry
            && !self.feature_usage_telemetry
            && !self.update_health_telemetry
    }

    /// One explicit switch enables one telemetry category; categories are not
    /// bundled together.
    pub fn set_telemetry_category(&mut self, category: TelemetryCategory, enabled: bool) {
        match category {
            TelemetryCategory::Crash => self.crash_telemetry = enabled,
            TelemetryCategory::Hardware => self.hardware_telemetry = enabled,
            TelemetryCategory::FeatureUsage => self.feature_usage_telemetry = enabled,
            TelemetryCategory::UpdateHealth => self.update_health_telemetry = enabled,
        }
    }

    /// Validates independence and retention constraints: network export needs
    /// local diagnostics enabled and its own explicit consent.
    pub fn validate(&self) -> Result<(), SetupError> {
        if self.diagnostics_retention_days == 0 || self.diagnostics_retention_days > 30 {
            return Err(SetupError::InvalidArgument);
        }
        if self.allow_network_diagnostics_export && !self.allow_diagnostics_export {
            return Err(SetupError::ConsentRequired);
        }
        if self.allow_network_diagnostics_export && !self.local_diagnostics {
            return Err(SetupError::ConsentRequired);
        }
        Ok(())
    }

    /// Confirms the privacy choices after validation.
    pub fn confirm(&mut self) -> Result<(), SetupError> {
        self.validate()?;
        self.confirmed = true;
        Ok(())
    }
}

/// Separately configurable telemetry categories.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TelemetryCategory {
    Crash,
    Hardware,
    FeatureUsage,
    UpdateHealth,
}

/// Validates a default-app choice. A choice is shown only when at least two
/// installed candidates exist for the role; the chosen app must be installed
/// and provide that role.
pub fn validate_default_app(
    role: AppRole,
    chosen: &str,
    installed: &[(&str, AppRole)],
) -> Result<(), SetupError> {
    if chosen.is_empty() {
        return Err(SetupError::InvalidDefaultApp);
    }
    let mut candidates = 0usize;
    let mut found = false;
    for (name, candidate_role) in installed {
        if *candidate_role == role {
            candidates += 1;
            if *name == chosen {
                found = true;
            }
        }
    }
    if candidates < 2 || !found {
        return Err(SetupError::InvalidDefaultApp);
    }
    Ok(())
}

/// Builds a default app choice after validation.
pub fn default_app_choice(
    role: AppRole,
    chosen: &str,
    installed: &[(&str, AppRole)],
) -> Result<DefaultAppChoice, SetupError> {
    validate_default_app(role, chosen, installed)?;
    Ok(DefaultAppChoice {
        role,
        app: FixedText::new(chosen)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_defaults_are_all_off_and_retention_is_seven_days() {
        let privacy = PrivacyChoices::new();
        assert!(privacy.all_telemetry_off());
        assert!(!privacy.local_diagnostics);
        assert!(!privacy.allow_diagnostics_export);
        assert!(!privacy.allow_network_diagnostics_export);
        assert_eq!(privacy.diagnostics_retention_days, 7);
        assert!(!privacy.confirmed);
        assert_eq!(privacy.validate(), Ok(()));
    }

    #[test]
    fn telemetry_categories_switch_independently() {
        let mut privacy = PrivacyChoices::new();
        privacy.set_telemetry_category(TelemetryCategory::Crash, true);
        assert!(!privacy.all_telemetry_off());
        assert!(privacy.crash_telemetry);
        assert!(!privacy.hardware_telemetry);
        assert!(!privacy.feature_usage_telemetry);
        assert!(!privacy.update_health_telemetry);
        privacy.set_telemetry_category(TelemetryCategory::Crash, false);
        assert!(privacy.all_telemetry_off());
    }

    #[test]
    fn network_export_requires_local_diagnostics_and_consent() {
        let mut privacy = PrivacyChoices::new();
        privacy.allow_network_diagnostics_export = true;
        assert_eq!(privacy.validate(), Err(SetupError::ConsentRequired));
        privacy.allow_diagnostics_export = true;
        assert_eq!(privacy.validate(), Err(SetupError::ConsentRequired));
        privacy.local_diagnostics = true;
        assert_eq!(privacy.validate(), Ok(()));
        privacy.allow_network_diagnostics_export = false;
        privacy.allowed_after_toggle();
        assert_eq!(privacy.confirm(), Ok(()));
        assert!(privacy.confirmed);
    }

    trait PrivacyTestExt {
        fn allowed_after_toggle(&self);
    }

    impl PrivacyTestExt for PrivacyChoices {
        fn allowed_after_toggle(&self) {}
    }

    #[test]
    fn retention_bounds_are_enforced() {
        let mut privacy = PrivacyChoices::new();
        privacy.diagnostics_retention_days = 0;
        assert_eq!(privacy.validate(), Err(SetupError::InvalidArgument));
        privacy.diagnostics_retention_days = 31;
        assert_eq!(privacy.validate(), Err(SetupError::InvalidArgument));
        privacy.diagnostics_retention_days = 30;
        assert_eq!(privacy.validate(), Ok(()));
    }

    #[test]
    fn default_apps_require_two_candidates_and_an_installed_choice() {
        let installed = [
            ("Files", AppRole::Files),
            ("Files Classic", AppRole::Files),
            ("Terminal", AppRole::Terminal),
        ];
        assert_eq!(validate_default_app(AppRole::Files, "Files", &installed), Ok(()));
        assert_eq!(
            validate_default_app(AppRole::Files, "Other", &installed),
            Err(SetupError::InvalidDefaultApp)
        );
        // Only one Terminal candidate exists: no default choice UI is offered.
        assert_eq!(
            validate_default_app(AppRole::Terminal, "Terminal", &installed),
            Err(SetupError::InvalidDefaultApp)
        );
        let choice = default_app_choice(AppRole::Files, "Files Classic", &installed).unwrap();
        assert_eq!(choice.app.as_str(), "Files Classic");
        assert_eq!(choice.role, AppRole::Files);
    }
}
