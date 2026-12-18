//! Resumable first-run setup wizard state machine.
//!
//! The wizard is a bounded, allocation-free policy model. It stores only
//! non-secret setup choices. Passwords and PINs are checked and discarded;
//! they are never copied into the wizard or into a resume snapshot.

use crate::preview::{Preview, PreviewEvent};
use crate::privacy::{
    AppRole, BackupChoice, DefaultAppChoice, MAX_DEFAULT_APP_CHOICES, PrivacyChoices,
    UpdatePreference, default_app_choice,
};
use crate::{FixedText, SetupError};

/// Number of first-run setup steps.
pub const SETUP_STEP_COUNT: usize = 14;

/// Marker written only after the setup transaction succeeds.
pub const SETUP_COMPLETE_MARKER: &str = "setup-complete";

/// First-run setup steps in deterministic order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum SetupStep {
    Welcome,
    Locale,
    Time,
    Network,
    Accessibility,
    Display,
    Audio,
    Privacy,
    Account,
    DefaultApps,
    Updates,
    Backup,
    Summary,
    Apply,
}

impl SetupStep {
    /// All setup steps in order.
    pub const ALL: [Self; SETUP_STEP_COUNT] = [
        Self::Welcome,
        Self::Locale,
        Self::Time,
        Self::Network,
        Self::Accessibility,
        Self::Display,
        Self::Audio,
        Self::Privacy,
        Self::Account,
        Self::DefaultApps,
        Self::Updates,
        Self::Backup,
        Self::Summary,
        Self::Apply,
    ];

    /// Zero-based position in the wizard.
    pub const fn index(self) -> usize {
        self as usize
    }

    /// Stable lowercase step name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Locale => "locale",
            Self::Time => "time",
            Self::Network => "network",
            Self::Accessibility => "accessibility",
            Self::Display => "display",
            Self::Audio => "audio",
            Self::Privacy => "privacy",
            Self::Account => "account",
            Self::DefaultApps => "default-apps",
            Self::Updates => "updates",
            Self::Backup => "backup",
            Self::Summary => "summary",
            Self::Apply => "apply",
        }
    }

    /// English display title.
    pub const fn title(self) -> &'static str {
        match self {
            Self::Welcome => "Welcome to NOVA OS",
            Self::Locale => "Language and keyboard",
            Self::Time => "Time and region",
            Self::Network => "Network",
            Self::Accessibility => "Accessibility",
            Self::Display => "Display",
            Self::Audio => "Audio",
            Self::Privacy => "Privacy",
            Self::Account => "Owner account",
            Self::DefaultApps => "Default applications",
            Self::Updates => "Updates",
            Self::Backup => "Backup and recovery",
            Self::Summary => "Review",
            Self::Apply => "Apply setup",
        }
    }
}

/// Locale, region and keyboard layout carried from the installer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LocaleSettings {
    pub language: FixedText<16>,
    pub region: FixedText<8>,
    pub keyboard_layout: FixedText<16>,
}

impl LocaleSettings {
    /// English and US English baseline only.
    pub fn english() -> Self {
        Self {
            language: text::<16>("en-US"),
            region: text::<8>("US"),
            keyboard_layout: text::<16>("us"),
        }
    }

    /// Validates the bounded tags.
    pub fn validate(&self) -> Result<(), SetupError> {
        if self.language.is_empty() || self.region.is_empty() || self.keyboard_layout.is_empty() {
            return Err(SetupError::InvalidArgument);
        }
        Ok(())
    }
}

impl Default for LocaleSettings {
    fn default() -> Self {
        Self::english()
    }
}

/// Time zone and consent for network time.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TimeSettings {
    pub time_zone: FixedText<32>,
    pub network_time: bool,
}

impl TimeSettings {
    /// UTC by default; network time requires explicit opt-in.
    pub fn new() -> Self {
        Self {
            time_zone: text::<32>("UTC"),
            network_time: false,
        }
    }

    /// Validates the bounded time-zone tag.
    pub fn validate(&self) -> Result<(), SetupError> {
        let value = self.time_zone.as_str();
        if value.is_empty()
            || !value.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_' | b'-' | b'+' | b'.')
            })
        {
            return Err(SetupError::InvalidArgument);
        }
        Ok(())
    }
}

impl Default for TimeSettings {
    fn default() -> Self {
        Self::new()
    }
}

/// Optional network choice; offline setup is always available.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NetworkChoice {
    #[default]
    Offline,
    WiredDhcp,
    WiredStatic,
}

/// Accessibility choices with early preview values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccessibilitySettings {
    pub text_scale_percent: u16,
    pub interface_scale_percent: u16,
    pub linked_scaling: bool,
    pub reduced_motion: bool,
    pub high_contrast: bool,
}

impl AccessibilitySettings {
    /// Defaults are 100% scaling with no optional effects enabled.
    pub fn new() -> Self {
        Self {
            text_scale_percent: 100,
            interface_scale_percent: 100,
            linked_scaling: false,
            reduced_motion: false,
            high_contrast: false,
        }
    }

    /// Validates the approved scale ranges.
    pub fn validate(&self) -> Result<(), SetupError> {
        if !(75..=200).contains(&self.text_scale_percent)
            || !(100..=200).contains(&self.interface_scale_percent)
        {
            return Err(SetupError::InvalidArgument);
        }
        Ok(())
    }
}

impl Default for AccessibilitySettings {
    fn default() -> Self {
        Self::new()
    }
}

/// Display mode and interface scale.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DisplaySettings {
    pub width: u32,
    pub height: u32,
    pub interface_scale_percent: u16,
}

impl DisplaySettings {
    /// The firmware-safe default used by setup.
    pub const fn default_config() -> Self {
        Self {
            width: 1024,
            height: 768,
            interface_scale_percent: 100,
        }
    }

    /// Validates geometry and scale limits.
    pub fn validate(&self) -> Result<(), SetupError> {
        if !(640..=4096).contains(&self.width)
            || !(480..=2160).contains(&self.height)
            || !(100..=200).contains(&self.interface_scale_percent)
        {
            return Err(SetupError::InvalidArgument);
        }
        Ok(())
    }
}

impl Default for DisplaySettings {
    fn default() -> Self {
        Self::default_config()
    }
}

/// Audio output preference. The startup sound is off by default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AudioSettings {
    pub output_device: FixedText<32>,
    pub volume_percent: u8,
    pub muted: bool,
    pub startup_sound: bool,
}

impl AudioSettings {
    /// Auto device, 50% volume, unmuted, startup sound off.
    pub fn new() -> Self {
        Self {
            output_device: text::<32>("Auto"),
            volume_percent: 50,
            muted: false,
            startup_sound: false,
        }
    }

    /// Validates volume and device fields.
    pub fn validate(&self) -> Result<(), SetupError> {
        if self.output_device.is_empty() || self.volume_percent > 100 {
            return Err(SetupError::InvalidArgument);
        }
        Ok(())
    }
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self::new()
    }
}

/// Role of the first account. First-run setup creates the owner account.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum AccountRole {
    #[default]
    Owner,
    Admin,
    Standard,
}

/// Account draft. Credentials are validated and discarded, never stored.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AccountDraft {
    pub role: AccountRole,
    pub username: FixedText<32>,
    pub display_name: FixedText<64>,
    credential_ready: bool,
    pin_set: bool,
}

impl AccountDraft {
    /// Empty owner draft.
    pub const fn new() -> Self {
        Self {
            role: AccountRole::Owner,
            username: FixedText::empty(),
            display_name: FixedText::empty(),
            credential_ready: false,
            pin_set: false,
        }
    }

    /// Restores a non-secret draft identity after an interruption.
    pub fn restore_identity(
        role: AccountRole,
        username: FixedText<32>,
        display_name: FixedText<64>,
    ) -> Self {
        Self {
            role,
            username,
            display_name,
            credential_ready: false,
            pin_set: false,
        }
    }

    /// Sets and validates the account name fields.
    pub fn set_identity(&mut self, username: &str, display_name: &str) -> Result<(), SetupError> {
        if !valid_username(username) {
            return Err(SetupError::InvalidAccount);
        }
        let username = FixedText::new(username)?;
        let display_name = FixedText::new(display_name)?;
        self.username = username;
        self.display_name = display_name;
        self.credential_ready = false;
        self.pin_set = false;
        Ok(())
    }

    /// Validates a password and optional PIN, then records only readiness
    /// flags. No password or PIN bytes are retained.
    pub fn set_credentials(
        &mut self,
        password: &str,
        confirmation: &str,
        pin: Option<&str>,
    ) -> Result<(), SetupError> {
        if !valid_password(password) || password != confirmation {
            return Err(SetupError::InvalidAccount);
        }
        if let Some(value) = pin
            && !valid_pin(value)
        {
            return Err(SetupError::InvalidAccount);
        }
        self.credential_ready = true;
        self.pin_set = pin.is_some();
        Ok(())
    }

    /// Clears credential readiness so a restored draft must authenticate again.
    pub fn clear_credentials(&mut self) {
        self.credential_ready = false;
        self.pin_set = false;
    }

    /// True when a PIN was supplied during credential validation.
    pub const fn pin_is_set(&self) -> bool {
        self.pin_set
    }

    /// True when valid credentials were supplied in this editable session.
    /// The credentials themselves are never retained.
    pub const fn credentials_ready(&self) -> bool {
        self.credential_ready
    }

    /// Validates that this is a complete first-run owner account.
    pub fn validate_owner(&self) -> Result<(), SetupError> {
        if self.role != AccountRole::Owner
            || !valid_username(self.username.as_str())
            || self.display_name.is_empty()
            || self.display_name.as_str().trim().is_empty()
            || !self.credential_ready
        {
            return Err(SetupError::InvalidAccount);
        }
        Ok(())
    }
}

impl Default for AccountDraft {
    fn default() -> Self {
        Self::new()
    }
}

/// Non-secret values passed to the transactional setup apply operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SetupApplyPlan {
    pub locale: LocaleSettings,
    pub time: TimeSettings,
    pub network: NetworkChoice,
    pub accessibility: AccessibilitySettings,
    pub display: DisplaySettings,
    pub audio: AudioSettings,
    pub privacy: PrivacyChoices,
    pub account_role: AccountRole,
    pub account_username: FixedText<32>,
    pub account_display_name: FixedText<64>,
    pub default_apps: [Option<DefaultAppChoice>; MAX_DEFAULT_APP_CHOICES],
    pub update_preference: UpdatePreference,
    pub backup_choice: BackupChoice,
    pub restart_needed: bool,
}

/// Result of applying setup. The marker is true only after success.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SetupExit {
    pub applied: bool,
    pub setup_complete_marker: bool,
    pub restart_needed: bool,
}

/// Complete resumable snapshot. It contains no password or PIN bytes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SetupSnapshot {
    pub step: SetupStep,
    pub completed_bits: u16,
    pub express_used: bool,
    pub locale: LocaleSettings,
    pub time: TimeSettings,
    pub network: NetworkChoice,
    pub accessibility: AccessibilitySettings,
    pub display: DisplaySettings,
    pub audio: AudioSettings,
    pub privacy: PrivacyChoices,
    pub account_role: AccountRole,
    pub account_username: FixedText<32>,
    pub account_display_name: FixedText<64>,
    pub default_apps: [Option<DefaultAppChoice>; MAX_DEFAULT_APP_CHOICES],
    pub update_preference: UpdatePreference,
    pub backup_choice: BackupChoice,
    pub applied: bool,
    pub complete: bool,
    pub restart_needed: bool,
    pub last_apply_failed: bool,
}

/// First-run setup wizard state machine.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SetupWizard {
    step: SetupStep,
    completed_bits: u16,
    express_used: bool,
    locale: LocaleSettings,
    time: TimeSettings,
    network: NetworkChoice,
    accessibility: AccessibilitySettings,
    display: DisplaySettings,
    display_preview: Preview<DisplaySettings>,
    audio: AudioSettings,
    audio_preview: Preview<AudioSettings>,
    privacy: PrivacyChoices,
    account: AccountDraft,
    default_apps: [Option<DefaultAppChoice>; MAX_DEFAULT_APP_CHOICES],
    update_preference: UpdatePreference,
    backup_choice: BackupChoice,
    applied: bool,
    complete: bool,
    restart_needed: bool,
    last_apply_failed: bool,
}

impl SetupWizard {
    /// Creates a fresh wizard at Welcome with privacy-safe defaults.
    pub fn new() -> Self {
        let display = DisplaySettings::default_config();
        let audio = AudioSettings::new();
        Self {
            step: SetupStep::Welcome,
            completed_bits: 0,
            express_used: false,
            locale: LocaleSettings::english(),
            time: TimeSettings::new(),
            network: NetworkChoice::Offline,
            accessibility: AccessibilitySettings::new(),
            display,
            display_preview: Preview::new(display),
            audio,
            audio_preview: Preview::new(audio),
            privacy: PrivacyChoices::new(),
            account: AccountDraft::new(),
            default_apps: [None; MAX_DEFAULT_APP_CHOICES],
            update_preference: UpdatePreference::NotConfigured,
            backup_choice: BackupChoice::NotConfigured,
            applied: false,
            complete: false,
            restart_needed: false,
            last_apply_failed: false,
        }
    }

    /// Current wizard step.
    pub const fn current_step(&self) -> SetupStep {
        self.step
    }

    /// True once setup has been applied successfully.
    pub const fn is_complete(&self) -> bool {
        self.complete
    }

    /// True when the express defaults path was selected.
    pub const fn express_used(&self) -> bool {
        self.express_used
    }

    /// True if the last transactional apply failed and setup is not complete.
    pub const fn last_apply_failed(&self) -> bool {
        self.last_apply_failed
    }

    /// True if a restart is needed after the completed apply.
    pub const fn restart_needed(&self) -> bool {
        self.restart_needed
    }

    /// Marker value, present only after a successful apply.
    pub const fn setup_complete_marker(&self) -> Option<&'static str> {
        if self.complete {
            Some(SETUP_COMPLETE_MARKER)
        } else {
            None
        }
    }

    /// Completed-bit mask, exposed for snapshot validation and tests.
    pub const fn completed_bits(&self) -> u16 {
        self.completed_bits
    }

    /// True when a step is marked complete.
    pub const fn is_step_complete(&self, step: SetupStep) -> bool {
        self.completed_bits & (1 << step.index()) != 0
    }

    /// Locale settings.
    pub const fn locale(&self) -> &LocaleSettings {
        &self.locale
    }

    /// Time settings.
    pub const fn time(&self) -> &TimeSettings {
        &self.time
    }

    /// Network choice.
    pub const fn network(&self) -> NetworkChoice {
        self.network
    }

    /// Accessibility settings.
    pub const fn accessibility(&self) -> &AccessibilitySettings {
        &self.accessibility
    }

    /// Effective display settings.
    pub const fn display(&self) -> &DisplaySettings {
        &self.display
    }

    /// Effective audio settings.
    pub const fn audio(&self) -> &AudioSettings {
        &self.audio
    }

    /// Privacy choices.
    pub const fn privacy(&self) -> &PrivacyChoices {
        &self.privacy
    }

    /// Account draft (never contains credentials).
    pub const fn account(&self) -> &AccountDraft {
        &self.account
    }

    /// Default application choices.
    pub const fn default_apps(&self) -> &[Option<DefaultAppChoice>; MAX_DEFAULT_APP_CHOICES] {
        &self.default_apps
    }

    /// Update preference.
    pub const fn update_preference(&self) -> UpdatePreference {
        self.update_preference
    }

    /// Backup choice.
    pub const fn backup_choice(&self) -> BackupChoice {
        self.backup_choice
    }

    /// Copies the resumable state. Credentials are never part of the snapshot.
    pub fn snapshot(&self) -> SetupSnapshot {
        SetupSnapshot {
            step: self.step,
            completed_bits: self.completed_bits,
            express_used: self.express_used,
            locale: self.locale,
            time: self.time,
            network: self.network,
            accessibility: self.accessibility,
            display: self.display,
            audio: self.audio,
            privacy: self.privacy,
            account_role: self.account.role,
            account_username: self.account.username,
            account_display_name: self.account.display_name,
            default_apps: self.default_apps,
            update_preference: self.update_preference,
            backup_choice: self.backup_choice,
            applied: self.applied,
            complete: self.complete,
            restart_needed: self.restart_needed,
            last_apply_failed: self.last_apply_failed,
        }
    }

    /// Restores an interrupted, incomplete setup. Account step completion is
    /// cleared so credentials must be entered again; no secret is saved.
    pub fn resume_from(snapshot: SetupSnapshot) -> Result<Self, SetupError> {
        if snapshot.complete || snapshot.applied {
            return Err(SetupError::AlreadyComplete);
        }
        let valid_mask = (1u16 << SETUP_STEP_COUNT) - 1;
        if snapshot.completed_bits & !valid_mask != 0 {
            return Err(SetupError::InvalidArgument);
        }
        let account_index = SetupStep::Account.index();
        let keep_mask = if account_index == 0 {
            0
        } else {
            (1u16 << account_index) - 1
        };
        let mut completed_bits = snapshot.completed_bits & keep_mask;
        let mut step = snapshot.step;
        if step.index() > account_index {
            step = SetupStep::Account;
        }
        if completed_bits & (1 << SetupStep::Privacy.index()) == 0
            && step.index() > SetupStep::Privacy.index()
        {
            step = SetupStep::Privacy;
        }
        // Clear any accidental bits beyond Account; keep the flow resumable.
        completed_bits &= (1u16 << account_index) - 1;
        let account = AccountDraft::restore_identity(
            snapshot.account_role,
            snapshot.account_username,
            snapshot.account_display_name,
        );
        Ok(Self {
            step,
            completed_bits,
            express_used: snapshot.express_used,
            locale: snapshot.locale,
            time: snapshot.time,
            network: snapshot.network,
            accessibility: snapshot.accessibility,
            display: snapshot.display,
            display_preview: Preview::new(snapshot.display),
            audio: snapshot.audio,
            audio_preview: Preview::new(snapshot.audio),
            privacy: snapshot.privacy,
            account,
            default_apps: snapshot.default_apps,
            update_preference: snapshot.update_preference,
            backup_choice: snapshot.backup_choice,
            applied: false,
            complete: false,
            restart_needed: false,
            last_apply_failed: snapshot.last_apply_failed,
        })
    }
}

impl Default for SetupWizard {
    fn default() -> Self {
        Self::new()
    }
}

fn text<const N: usize>(value: &str) -> FixedText<N> {
    match FixedText::new(value) {
        Ok(text) => text,
        Err(_) => FixedText::empty(),
    }
}

fn valid_username(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        && value
            .bytes()
            .next()
            .is_some_and(|byte| byte.is_ascii_alphanumeric())
}

fn valid_password(value: &str) -> bool {
    value.len() >= 8 && value.len() <= 256 && !value.bytes().any(|byte| byte == 0)
}

fn valid_pin(value: &str) -> bool {
    (4..=8).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_digit())
}

impl SetupWizard {
    fn ensure_editable(&self) -> Result<(), SetupError> {
        if self.complete || self.applied {
            return Err(SetupError::AlreadyComplete);
        }
        Ok(())
    }

    fn invalidate_from(&mut self, step: SetupStep) {
        let index = step.index();
        let keep = if index == 0 { 0 } else { (1u16 << index) - 1 };
        self.completed_bits &= keep;
        self.restart_needed = false;
        self.last_apply_failed = false;
        if self.step.index() > index {
            self.step = SetupStep::ALL[index];
        }
    }

    /// Sets locale, region and keyboard layout.
    pub fn set_locale(&mut self, locale: LocaleSettings) -> Result<(), SetupError> {
        self.ensure_editable()?;
        locale.validate()?;
        self.locale = locale;
        self.invalidate_from(SetupStep::Locale);
        Ok(())
    }

    /// Sets time-zone and network-time consent.
    pub fn set_time(&mut self, time: TimeSettings) -> Result<(), SetupError> {
        self.ensure_editable()?;
        time.validate()?;
        self.time = time;
        self.invalidate_from(SetupStep::Time);
        Ok(())
    }

    /// Sets the optional network choice.
    pub fn set_network_choice(&mut self, network: NetworkChoice) -> Result<(), SetupError> {
        self.ensure_editable()?;
        self.network = network;
        self.invalidate_from(SetupStep::Network);
        Ok(())
    }

    /// Sets accessibility scale and motion preferences.
    pub fn set_accessibility(
        &mut self,
        accessibility: AccessibilitySettings,
    ) -> Result<(), SetupError> {
        self.ensure_editable()?;
        accessibility.validate()?;
        self.accessibility = accessibility;
        self.invalidate_from(SetupStep::Accessibility);
        Ok(())
    }

    /// Sets display settings directly when no preview is active.
    pub fn set_display(&mut self, display: DisplaySettings) -> Result<(), SetupError> {
        self.ensure_editable()?;
        if self.display_preview.is_active() {
            return Err(SetupError::InvalidState);
        }
        display.validate()?;
        self.display = display;
        self.display_preview = Preview::new(display);
        self.invalidate_from(SetupStep::Display);
        Ok(())
    }

    /// Starts a ten-second display preview.
    pub fn start_display_preview(
        &mut self,
        display: DisplaySettings,
        now_ms: u32,
    ) -> Result<(), SetupError> {
        self.ensure_editable()?;
        display.validate()?;
        self.display_preview.start(display, now_ms)?;
        self.invalidate_from(SetupStep::Display);
        Ok(())
    }

    /// Polls the display preview for automatic revert after ten seconds.
    pub fn poll_display_preview(&mut self, now_ms: u32) -> PreviewEvent {
        self.display_preview.poll(now_ms)
    }

    /// Applies the pending display preview value.
    pub fn apply_display_preview(&mut self) -> Result<(), SetupError> {
        self.ensure_editable()?;
        let value = self.display_preview.apply()?;
        value.validate()?;
        self.display = value;
        self.display_preview = Preview::new(value);
        self.invalidate_from(SetupStep::Display);
        Ok(())
    }

    /// Reverts the pending display preview value.
    pub fn revert_display_preview(&mut self) -> Result<(), SetupError> {
        self.ensure_editable()?;
        self.display_preview.revert()?;
        self.invalidate_from(SetupStep::Display);
        Ok(())
    }

    /// Sets audio settings directly when no preview is active.
    pub fn set_audio(&mut self, audio: AudioSettings) -> Result<(), SetupError> {
        self.ensure_editable()?;
        if self.audio_preview.is_active() {
            return Err(SetupError::InvalidState);
        }
        audio.validate()?;
        self.audio = audio;
        self.audio_preview = Preview::new(audio);
        self.invalidate_from(SetupStep::Audio);
        Ok(())
    }

    /// Starts a ten-second audio preview.
    pub fn start_audio_preview(
        &mut self,
        audio: AudioSettings,
        now_ms: u32,
    ) -> Result<(), SetupError> {
        self.ensure_editable()?;
        audio.validate()?;
        self.audio_preview.start(audio, now_ms)?;
        self.invalidate_from(SetupStep::Audio);
        Ok(())
    }

    /// Polls the audio preview for automatic revert after ten seconds.
    pub fn poll_audio_preview(&mut self, now_ms: u32) -> PreviewEvent {
        self.audio_preview.poll(now_ms)
    }

    /// Applies the pending audio preview value.
    pub fn apply_audio_preview(&mut self) -> Result<(), SetupError> {
        self.ensure_editable()?;
        let value = self.audio_preview.apply()?;
        value.validate()?;
        self.audio = value;
        self.audio_preview = Preview::new(value);
        self.invalidate_from(SetupStep::Audio);
        Ok(())
    }

    /// Reverts the pending audio preview value.
    pub fn revert_audio_preview(&mut self) -> Result<(), SetupError> {
        self.ensure_editable()?;
        self.audio_preview.revert()?;
        self.invalidate_from(SetupStep::Audio);
        Ok(())
    }

    /// Replaces privacy choices; the caller must still confirm them.
    pub fn set_privacy(&mut self, privacy: PrivacyChoices) -> Result<(), SetupError> {
        self.ensure_editable()?;
        privacy.validate()?;
        self.privacy = privacy;
        self.invalidate_from(SetupStep::Privacy);
        Ok(())
    }

    /// Mutable access to privacy choices, invalidating confirmation.
    pub fn privacy_mut(&mut self) -> Result<&mut PrivacyChoices, SetupError> {
        self.ensure_editable()?;
        self.privacy.confirmed = false;
        self.invalidate_from(SetupStep::Privacy);
        Ok(&mut self.privacy)
    }

    /// Validates and confirms the displayed privacy page.
    pub fn confirm_privacy(&mut self) -> Result<(), SetupError> {
        self.ensure_editable()?;
        self.privacy.confirm()?;
        self.invalidate_from(SetupStep::Privacy);
        Ok(())
    }

    /// Sets the owner account identity. Credentials remain unset.
    pub fn set_account_identity(
        &mut self,
        username: &str,
        display_name: &str,
    ) -> Result<(), SetupError> {
        self.ensure_editable()?;
        let mut account = AccountDraft::new();
        account.set_identity(username, display_name)?;
        self.account = account;
        self.invalidate_from(SetupStep::Account);
        Ok(())
    }

    /// Validates and discards password/PIN input, keeping readiness flags only.
    pub fn set_account_credentials(
        &mut self,
        password: &str,
        confirmation: &str,
        pin: Option<&str>,
    ) -> Result<(), SetupError> {
        self.ensure_editable()?;
        self.account.set_credentials(password, confirmation, pin)?;
        self.invalidate_from(SetupStep::Account);
        Ok(())
    }

    /// Sets a default app for a role only when at least two candidates exist.
    pub fn set_default_app(
        &mut self,
        role: AppRole,
        chosen: &str,
        installed: &[(&str, AppRole)],
    ) -> Result<(), SetupError> {
        self.ensure_editable()?;
        let choice = default_app_choice(role, chosen, installed)?;
        let mut slot = None;
        for (index, existing) in self.default_apps.iter().enumerate() {
            if let Some(value) = existing {
                if value.role == role {
                    slot = Some(index);
                }
            } else if slot.is_none() {
                slot = Some(index);
            }
        }
        let index = slot.ok_or(SetupError::InvalidDefaultApp)?;
        self.default_apps[index] = Some(choice);
        self.invalidate_from(SetupStep::DefaultApps);
        Ok(())
    }

    /// Sets the update preference.
    pub fn set_update_preference(
        &mut self,
        preference: UpdatePreference,
    ) -> Result<(), SetupError> {
        self.ensure_editable()?;
        if preference == UpdatePreference::NotConfigured {
            return Err(SetupError::InvalidArgument);
        }
        self.update_preference = preference;
        self.invalidate_from(SetupStep::Updates);
        Ok(())
    }

    /// Sets the backup/recovery choice. Cloud backup is not represented.
    pub fn set_backup_choice(&mut self, choice: BackupChoice) -> Result<(), SetupError> {
        self.ensure_editable()?;
        if choice == BackupChoice::NotConfigured {
            return Err(SetupError::InvalidArgument);
        }
        self.backup_choice = choice;
        self.invalidate_from(SetupStep::Backup);
        Ok(())
    }

    /// Express path: fills safe defaults and jumps to Privacy, which still
    /// requires explicit confirmation, followed by owner account creation.
    pub fn use_defaults(&mut self) -> Result<(), SetupError> {
        self.ensure_editable()?;
        self.locale = LocaleSettings::english();
        self.time = TimeSettings::new();
        self.network = NetworkChoice::Offline;
        self.accessibility = AccessibilitySettings::new();
        self.display = DisplaySettings::default_config();
        self.display_preview = Preview::new(self.display);
        self.audio = AudioSettings::new();
        self.audio_preview = Preview::new(self.audio);
        self.privacy = PrivacyChoices::new();
        self.account = AccountDraft::new();
        self.default_apps = [None; MAX_DEFAULT_APP_CHOICES];
        self.update_preference = UpdatePreference::Notify;
        self.backup_choice = BackupChoice::Skip;
        self.express_used = true;
        self.applied = false;
        self.complete = false;
        self.restart_needed = false;
        self.last_apply_failed = false;
        self.completed_bits = (1u16 << SetupStep::Privacy.index()) - 1;
        self.step = SetupStep::Privacy;
        Ok(())
    }

    fn validate_default_apps(&self) -> Result<(), SetupError> {
        for choice in self.default_apps.iter().flatten() {
            if choice.app.is_empty() {
                return Err(SetupError::InvalidDefaultApp);
            }
        }
        Ok(())
    }

    fn validate_summary(&self) -> Result<(), SetupError> {
        let required_bits = (1u16 << SetupStep::Summary.index()) - 1;
        if self.completed_bits & required_bits != required_bits {
            return Err(SetupError::StepIncomplete);
        }
        self.locale.validate()?;
        self.time.validate()?;
        self.accessibility.validate()?;
        self.display.validate()?;
        self.audio.validate()?;
        self.privacy.validate()?;
        if !self.privacy.confirmed {
            return Err(SetupError::StepIncomplete);
        }
        self.account.validate_owner()?;
        self.validate_default_apps()?;
        if self.update_preference == UpdatePreference::NotConfigured
            || self.backup_choice == BackupChoice::NotConfigured
        {
            return Err(SetupError::StepIncomplete);
        }
        Ok(())
    }

    fn validate_current_step(&self) -> Result<(), SetupError> {
        match self.step {
            SetupStep::Welcome | SetupStep::Network => Ok(()),
            SetupStep::Locale => self.locale.validate(),
            SetupStep::Time => self.time.validate(),
            SetupStep::Accessibility => self.accessibility.validate(),
            SetupStep::Display => {
                if self.display_preview.is_active() {
                    Err(SetupError::StepIncomplete)
                } else {
                    self.display.validate()
                }
            }
            SetupStep::Audio => {
                if self.audio_preview.is_active() {
                    Err(SetupError::StepIncomplete)
                } else {
                    self.audio.validate()
                }
            }
            SetupStep::Privacy => {
                self.privacy.validate()?;
                if self.privacy.confirmed {
                    Ok(())
                } else {
                    Err(SetupError::StepIncomplete)
                }
            }
            SetupStep::Account => self.account.validate_owner(),
            SetupStep::DefaultApps => self.validate_default_apps(),
            SetupStep::Updates => {
                if self.update_preference == UpdatePreference::NotConfigured {
                    Err(SetupError::StepIncomplete)
                } else {
                    Ok(())
                }
            }
            SetupStep::Backup => {
                if self.backup_choice == BackupChoice::NotConfigured {
                    Err(SetupError::StepIncomplete)
                } else {
                    Ok(())
                }
            }
            SetupStep::Summary => self.validate_summary(),
            SetupStep::Apply => Err(SetupError::InvalidState),
        }
    }

    /// Validates the current step and moves forward one step.
    pub fn next_step(&mut self) -> Result<SetupStep, SetupError> {
        self.ensure_editable()?;
        if self.step == SetupStep::Apply {
            return Err(SetupError::InvalidState);
        }
        self.validate_current_step()?;
        let index = self.step.index();
        self.completed_bits |= 1u16 << index;
        self.step = SetupStep::ALL[index + 1];
        Ok(self.step)
    }

    /// Moves back one step while preserving completed progress.
    pub fn previous_step(&mut self) -> Result<SetupStep, SetupError> {
        self.ensure_editable()?;
        let index = self.step.index();
        if index == 0 {
            return Err(SetupError::InvalidState);
        }
        self.step = SetupStep::ALL[index - 1];
        Ok(self.step)
    }

    /// Builds the non-secret apply plan.
    fn apply_plan(&self) -> Result<SetupApplyPlan, SetupError> {
        let required_bits = (1u16 << SetupStep::Apply.index()) - 1;
        if self.step != SetupStep::Apply || self.completed_bits & required_bits != required_bits {
            return Err(SetupError::StepIncomplete);
        }
        if self.display_preview.is_active() || self.audio_preview.is_active() {
            return Err(SetupError::StepIncomplete);
        }
        self.validate_summary()?;
        self.privacy.validate()?;
        if !self.privacy.confirmed {
            return Err(SetupError::StepIncomplete);
        }
        self.account.validate_owner()?;
        Ok(SetupApplyPlan {
            locale: self.locale,
            time: self.time,
            network: self.network,
            accessibility: self.accessibility,
            display: self.display,
            audio: self.audio,
            privacy: self.privacy,
            account_role: self.account.role,
            account_username: self.account.username,
            account_display_name: self.account.display_name,
            default_apps: self.default_apps,
            update_preference: self.update_preference,
            backup_choice: self.backup_choice,
            restart_needed: self.display != DisplaySettings::default_config(),
        })
    }

    /// Applies setup transactionally through the supplied apply operation.
    /// The setup-complete marker is set only after the operation succeeds.
    pub fn apply_with<F>(&mut self, apply: F) -> Result<SetupExit, SetupError>
    where
        F: FnOnce(&SetupApplyPlan) -> Result<(), SetupError>,
    {
        self.ensure_editable()?;
        let plan = self.apply_plan()?;
        if apply(&plan).is_err() {
            self.last_apply_failed = true;
            self.applied = false;
            self.complete = false;
            self.restart_needed = false;
            return Err(SetupError::ApplyFailed);
        }
        self.applied = true;
        self.complete = true;
        self.last_apply_failed = false;
        self.restart_needed = plan.restart_needed;
        self.completed_bits |= 1u16 << SetupStep::Apply.index();
        Ok(SetupExit {
            applied: true,
            setup_complete_marker: true,
            restart_needed: plan.restart_needed,
        })
    }

    /// Applies setup and returns the completed snapshot so a persistence layer
    /// can commit the marker atomically. If that commit fails, the caller MUST
    /// call [`Self::mark_persistence_failed`] so the in-memory wizard returns
    /// to an editable, incomplete state and can retry.
    pub fn apply_with_snapshot<F>(&mut self, apply: F) -> Result<SetupSnapshot, SetupError>
    where
        F: FnOnce(&SetupApplyPlan) -> Result<(), SetupError>,
    {
        self.apply_with(apply)?;
        Ok(self.snapshot())
    }

    /// Reverts only the in-memory completion flags after a failed persistence
    /// commit. The wizard remains at the Apply step with all earlier choices
    /// intact and no setup-complete marker.
    pub fn mark_persistence_failed(&mut self) {
        self.applied = false;
        self.complete = false;
        self.restart_needed = false;
        self.last_apply_failed = true;
        self.completed_bits &= !(1u16 << SetupStep::Apply.index());
    }
}
